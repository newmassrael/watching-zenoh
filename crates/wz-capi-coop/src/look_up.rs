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
//! record keeps the first Hello whole, where it was read ([`FirstHello`]). A look takes the bytes
//! of its sockets and of what it keeps beside them as it begins and gives them back once its answer is
//! read (`PlaceHolder`): a transmit slot of the session's links, which the walk's own link has no
//! use of while the walk looks, so a session reserves nothing for its looks. Which sockets is the
//! ABI's: a socket for each interface on a host (`scout::LookMembers`), one datagram socket where
//! the platform walks no interface (`scout_datagram::LookSocket`), each called by the one function
//! the engine reads ([`LookupPort`]).

use core::alloc::Layout;
use core::ptr::NonNull;

use alloc::string::String;

use wz_capi_port::ScoutAsk;

use crate::arena::LinkCellFlag;
use wz_runtime_coop::faces::NodeZid;
use wz_runtime_coop::ClockSource;
use wz_session_core::bounded::ARENA_ALIGN;
use wz_session_core::byte_cells::{ByteBuf, LentByteCells};
use wz_session_core::caps;
use wz_session_core::credential_identity::zid_from_wire;
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::scouting_host::held_hello::{admits_locator, FirstHello};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::transport_refusal::Refusal;

use crate::scout_port::{AskSockets, OfLocator, PortPlace, Scouting, Windows};
pub use crate::scout_port::{LookupPort, LookupSockets};

/// What a session whose node is looked up asks of its walk (`DialFrom::LookedUp`).
#[derive(Clone)]
pub struct LookAsk {
    /// The sockets the look asks by, of the ABI's platform, whose place the ABI's held places lay
    /// out (`HeldPlaces::with_lookup` of [`lookup_place`]).
    pub port: LookupPort,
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
    pub const fn dials_under(limits: &wz_session_core::limits::RuntimeLimits) -> usize {
        match limits.max_static_connect().most() {
            Some(most) if most < caps::SCOUT_HELLO_LOCATORS => most,
            _ => caps::SCOUT_HELLO_LOCATORS,
        }
    }
}

/// How a host's lookup sockets are opened, as zenoh's scout reads them from its config
/// (`zenoh/src/api/scouting.rs` @ `Runtime::bind_ucast_port(iface, multicast_ttl).ok()`).
#[derive(Clone, Debug)]
pub struct LookSockets {
    /// `scouting/multicast/interface`: the interfaces the Scout leaves by, each an address or an
    /// interface's name, comma-separated; `None` for upstream's `auto`.
    pub interface: Option<String>,
    /// See [`AskSockets::of_locator`].
    pub of_locator: OfLocator,
    /// `scouting/multicast/ttl`: the Scout's hop limit, `None` for the system's.
    pub ttl: Option<u32>,
    /// Whether the Scout is looped back to this host's own sockets: the session's
    /// `multicast-loopback` policy.
    pub loopback: MulticastLoopback,
}

/// What a look keeps beside its sockets: the record each datagram is read into and the Hello it
/// took is kept in, and the scout under way.
struct LookState {
    record: FirstHello,
    /// `None` between looks; kept once a node answered, until its answer is read.
    looking: Option<Scouting>,
}

// A look's place is given back with no drop of what it keeps beside its sockets.
const _: () = assert!(!core::mem::needs_drop::<LookState>());

/// The layout of the place a lookup over `port` holds: what a look keeps (`LookState`), then its
/// sockets, which the port's calls read there. What a session that may look its node up has room
/// for (`HeldPlaces::with_lookup`), so neither the session's state nor the frame of the open that
/// makes the lookup holds those bytes.
pub fn lookup_place(port: LookupPort) -> Layout {
    port.look()
}

/// [`lookup_place`] of the sockets `T`, for a build's own regions.
pub const fn lookup_place_of<T: LookupSockets>() -> Layout {
    place_of(Layout::new::<Option<T>>())
}

/// Where the sockets lie in the place of a lookup, whatever they are: past what a look keeps, so
/// that state is read with nothing asked of the port.
const SOCKETS_AT: usize = core::mem::size_of::<LookState>();

/// The layout of the place of a lookup whose sockets are laid out as `sockets`. A build whose
/// sockets ask for more than the alignment of what a look keeps, which [`SOCKETS_AT`] is
/// aligned to, or whose place is past the address space, does not compile.
pub(crate) const fn place_of(sockets: Layout) -> Layout {
    let state = Layout::new::<LookState>();
    assert!(sockets.align() <= state.align() && state.align() <= ARENA_ALIGN);
    let (whole, at) = match state.extend(sockets) {
        Ok(placed) => placed,
        Err(_) => (sockets, usize::MAX),
    };
    assert!(at == SOCKETS_AT);
    whole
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

/// The bytes a cell holds so that the place `look` ([`lookup_place`]) lies in it wherever the cell
/// starts.
pub(crate) const fn cell_holding(look: Layout) -> usize {
    look.size().saturating_add(ARENA_ALIGN - 1)
}

/// Whether cells of `bytes` each hold the place of a look over `port` ([`cell_holding`]): what
/// the open asks of the room its plan gives the looks before it takes anything ([`admit`]), and
/// what a lookup's holder asks of the cells it is made over.
fn room_holds(port: LookupPort, bytes: usize) -> bool {
    bytes >= cell_holding(lookup_place(port))
}

/// Judge, before the open takes anything, the room its plan gives the looks of a session that
/// looks its node up as `ask` says: cells of `room_bytes` (`ArenaPlan::lookup_room_bytes`)
/// too short for a look's place, or none, are no memory for a look, and the open is refused with
/// nothing to give back. A session that looks nothing up (`None`) is admitted.
pub(crate) fn admit(
    ask: Option<&LookAsk>,
    room_bytes: usize,
) -> Result<(), crate::arena::ArenaRefused> {
    match ask {
        Some(ask) if !room_holds(ask.port, room_bytes) => {
            Err(crate::arena::ArenaRefused::NoMemory {
                bytes: lookup_place(ask.port).size(),
            })
        }
        _ => Ok(()),
    }
}

/// What gives a lookup the bytes of its looks' place: a table of cells of the session's arena, its
/// links' transmit slots, or the one its plan lays out where those are too short to hold a look
/// (`ArenaPlan::lay_lookup`).
pub(crate) type LookupRoom = LentByteCells<LinkCellFlag>;

/// What a look's place lies in, given back as it is dropped.
type LookBytes = ByteBuf<LinkCellFlag>;

/// The place of a look: its sockets and what it keeps beside them.
struct LookPlace {
    /// Declared before the bytes it lies in, so the sockets are let go of before those are given
    /// back.
    at: PortPlace,
    _bytes: LookBytes,
}

impl LookPlace {
    /// `place`, which lies in `bytes`, written with no sockets of `port`'s and no look.
    ///
    /// # Safety
    /// The place is of [`lookup_place`]'s layout and `bytes`' alone to lend, and holds no value to
    /// drop.
    unsafe fn placed(port: LookupPort, place: NonNull<u8>, bytes: LookBytes) -> Self {
        // SAFETY: the caller's contract: the sockets lie at `SOCKETS_AT` in the place (`place_of`).
        let at = unsafe { PortPlace::over(port, place.add(SOCKETS_AT)) };
        let held = Self { at, _bytes: bytes };
        let none = LookState {
            record: FirstHello::new(),
            looking: None,
        };
        // SAFETY: what a look keeps lies at the start of the place, aligned.
        unsafe { held.state_at().write(none) };
        held
    }

    /// Where what the look keeps beside its sockets lies.
    fn state_at(&self) -> NonNull<LookState> {
        // SAFETY: `placed` made the sockets' place this far into the look's.
        unsafe { self.at.at().sub(SOCKETS_AT) }.cast()
    }

    fn state(&self) -> &LookState {
        // SAFETY: `placed` wrote it, and only this value reaches it.
        unsafe { self.state_at().as_ref() }
    }

    /// The sockets' place, and what the look keeps beside them.
    fn parts(&mut self) -> (&PortPlace, &mut LookState) {
        // SAFETY: as in `state`; it lies before the sockets, which the port alone reaches.
        let state = unsafe { self.state_at().as_mut() };
        (&self.at, state)
    }
}

/// The one who holds a look's place, which each look reads the same wherever it lies: a session
/// whose tables lie in its arena takes a cell of them for each look and gives it back once its
/// answer is read, so the link the walk dials next may take the same cell.
struct PlaceHolder {
    port: LookupPort,
    room: LookupRoom,
    /// The place of the look under way, or of the look that found a node until its answer is read.
    held: Option<LookPlace>,
}

impl PlaceHolder {
    /// The holder of the place of looks over `port` in a cell of `room`; `None` where it has no
    /// cell, or cells too short for the place ([`room_holds`]).
    fn over(port: LookupPort, room: LookupRoom) -> Option<Self> {
        room_holds(port, room.size()).then_some(Self {
            port,
            room,
            held: None,
        })
    }

    /// The place of a look that begins, its record of no Hello: in a free cell, from the first of
    /// its bytes aligned for the place. `None` where every cell is lent.
    fn begin(&mut self) -> Option<&mut LookPlace> {
        let mut bytes = self.room.claim()?;
        let base = NonNull::from(bytes.as_mut_slice()).cast::<u8>();
        // SAFETY: the cell holds the place from the first of its bytes aligned for an arena's
        // spans (`over`, `place_of`). It is the place's alone until the place drops it, after the
        // sockets in it, and whatever it held before has no drop.
        let place = unsafe {
            let aligned = base.add(base.align_offset(ARENA_ALIGN));
            LookPlace::placed(self.port, aligned, bytes)
        };
        Some(self.held.insert(place))
    }

    /// The place held; `None` between looks.
    fn held(&self) -> Option<&LookPlace> {
        self.held.as_ref()
    }

    /// The place held, to write; `None` between looks.
    fn held_mut(&mut self) -> Option<&mut LookPlace> {
        self.held.as_mut()
    }

    /// Let go of the look in the place: its sockets closed, and the place given back.
    fn let_go(&mut self) {
        self.held = None;
    }
}

/// Why a look found no node.
#[derive(Clone, Copy)]
enum NoneFound {
    /// No Scout left a socket.
    NotAsked,
    /// One left, and no node answered it.
    NotAnswered,
    /// One left, and every socket was lost before an answer came in by it.
    SocketsLost,
}

/// What a dial walk that looks its node up keeps: who holds the place of its looks, and the node
/// the last look found.
pub(crate) struct Lookup {
    place: PlaceHolder,
    found: Option<NodeZid>,
    /// What the last look came to where it found no node, read as it ends ([`Self::why_none`]).
    none: NoneFound,
}

// SAFETY: the room and the place are the session's arena's or the allocator's, reached only
// through `&mut self` under the session's lock, as the links' own buffers of the same tables are;
// the sockets held there are `Send` (`LookupSockets`), and the record is bytes.
unsafe impl Send for Lookup {}
// SAFETY: a shared reference reads none of the place.
unsafe impl Sync for Lookup {}

impl Lookup {
    /// A lookup whose looks open sockets through `port` in a place of `room`; `None` where it is too
    /// short for that place ([`lookup_place`]).
    pub(crate) fn new(port: LookupPort, room: LookupRoom) -> Option<Self> {
        Some(Self {
            place: PlaceHolder::over(port, room)?,
            found: None,
            none: NoneFound::NotAsked,
        })
    }

    /// Begin a look as `ask` says, its Scouts naming `asker`: the node a look before found
    /// forgotten, the sockets opened and the first Scout sent, from which its budget runs on
    /// `clock` ([`Scouting::begin`]). `false` where no socket opens, or no bytes are left to open
    /// one in: the look ends at once with no node.
    pub(crate) fn begin(
        &mut self,
        ask: &LookAsk,
        asker: Option<SessionZid>,
        clock: &dyn ClockSource,
    ) -> bool {
        self.end();
        self.found = None;
        self.none = NoneFound::NotAsked;
        let Some(held) = self.place.begin() else {
            return false;
        };
        let (at, state) = held.parts();
        state.record.read_chains_by(ask.scout.chains);
        let sockets = AskSockets {
            interface: ask.sockets.interface.as_deref(),
            of_locator: ask.sockets.of_locator,
            ttl: ask.sockets.ttl,
            loopback: ask.sockets.loopback,
        };
        let windows = Windows {
            exit_on_first: true,
            again: ask.asks_again,
        };
        // A look that asked nobody is told as one that found no node, whatever kept it from asking.
        let why = &mut wz_session_core::transport_refusal::LinkOpenError::Refused;
        state.looking = Scouting::begin(at, &ask.scout, &sockets, asker, windows, clock, why);
        let begun = state.looking.is_some();
        if !begun {
            self.end();
        }
        begun
    }

    /// Read what the sockets hold and the clock at `now_us` for the look under way: where the
    /// look stands. A look that found none lets its sockets and its place go; one that found its
    /// node is over once its answer is read ([`Self::write_rows`]).
    pub(crate) fn step(&mut self, now_us: u64) -> LookStep {
        let Some(held) = self.place.held_mut() else {
            return LookStep::Idle;
        };
        let (at, state) = held.parts();
        let Some(looking) = state.looking.as_mut() else {
            return LookStep::Idle;
        };
        let (takes, bytes) = state.record.reading();
        // Nothing is read over the Hello of a look whose answer is not read yet.
        while !takes.holds() && looking.read_one(at, takes, bytes) {}
        let goes_on = looking.turn(at, now_us);
        if state.record.hello().is_some() {
            return LookStep::Found;
        }
        if goes_on {
            return LookStep::Waiting;
        }
        self.end();
        LookStep::NoneFound
    }

    /// End the look under way, its sockets and its place let go of: why it found no node
    /// ([`Self::why_none`]), `None` where none was under way.
    pub(crate) fn give_up(&mut self) -> Option<Refusal> {
        let was = self.until_us().is_some();
        self.end();
        was.then(|| self.why_none())
    }

    /// The look ended, its sockets let go of and the place they lay in after them.
    // Out of line: a look begun, one that found none, an answer read and a give-up each end one.
    #[inline(never)]
    fn end(&mut self) {
        if let Some(held) = self.place.held() {
            if let Some(looking) = &held.state().looking {
                self.none = match (looking.asked(), held.at.gone()) {
                    (false, _) => NoneFound::NotAsked,
                    (true, false) => NoneFound::NotAnswered,
                    (true, true) => NoneFound::SocketsLost,
                };
            }
        }
        self.place.let_go();
    }

    /// Why the last look ended with no node: none answered, none was asked, as no Scout left a
    /// socket, or none could be heard, as the sockets it left by were lost.
    pub(crate) fn why_none(&self) -> Refusal {
        match self.none {
            NoneFound::NotAsked => Refusal::ScoutNotSent,
            NoneFound::NotAnswered => Refusal::NoNodeFound,
            NoneFound::SocketsLost => Refusal::ScoutSocketsLost,
        }
    }

    /// Hand each locator of the node the last look found to `write`, as a stated endpoint's
    /// row is written (`wz_runtime_coop::locator_text::link_text`), in the order its Hello names them, as many as a
    /// Hello's row holds: the number `write` took. The node is kept for each link dialled to it
    /// ([`Self::found`]), and the look is over, its place given back: the link the walk dials next
    /// may take the very bytes the answer lay in.
    pub(crate) fn write_rows(&mut self, write: impl FnMut(&str) -> bool) -> usize {
        let taken = self.rows(write);
        self.end();
        taken
    }

    /// [`Self::write_rows`] with the look's place still held.
    fn rows(&mut self, mut write: impl FnMut(&str) -> bool) -> usize {
        let Some(hello) = self
            .place
            .held_mut()
            .and_then(|held| held.parts().1.record.hello())
        else {
            return 0;
        };
        let mut written = 0usize;
        let mut lent = 0usize;
        let Some(summary) = hello.read_each(0, &mut |text| {
            if lent == caps::SCOUT_HELLO_LOCATORS {
                return false;
            }
            // One longer than a row holds is passed over, never cut short.
            if !admits_locator(text.len()) {
                return true;
            }
            lent = lent.saturating_add(1);
            let view = wz_session_core::endpoint::read_endpoint(text);
            let read = wz_runtime_coop::locator_text::link_text(text, &view).unwrap_or(text);
            if write(read) {
                written = written.saturating_add(1);
            }
            true
        }) else {
            return 0;
        };
        self.found = zid_from_wire(summary.zid);
        written
    }

    /// When the look under way ends unanswered, on the session's clock in microseconds: the
    /// deadline of the walk's dial that the look is. `None` where no look is under way.
    pub(crate) fn until_us(&self) -> Option<u64> {
        let looking = self.place.held()?.state().looking.as_ref()?;
        Some(looking.until_ms().saturating_mul(1000))
    }

    /// The node the last look found, whose zid the InitAck of each link dialled to it must carry;
    /// `None` before a look found one.
    pub(crate) fn found(&self) -> Option<NodeZid> {
        self.found
    }
}

#[cfg(all(test, feature = "std"))]
mod tests;
