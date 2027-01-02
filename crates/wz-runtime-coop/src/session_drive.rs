// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative unicast session drive loop, over any datagram link.
//!
//! The MCU analog of `wz_runtime_tokio::session_glue::drive_session_until_terminal`,
//! minus the `tokio::select!`: a cooperative single-task polling loop. Every
//! decision PRIMITIVE is the shared `wz_session_core` SSOT — this module is
//! only the loop STRUCTURE that sequences them:
//!
//! - inbound: what [`SessionDatagramLink::next_unit`] hands is given with the time to the
//!   session's transport ([`UnicastTransport`]), whose receive dispatches it where the link
//!   holds it, stages its fragments and reports each outcome. The pump keeps no state of the receive between two datagrams.
//! - deadlines: the session's own timers, the transport's
//!   ([`wz_session_core::transport_timers::TransportTimers`]),
//!   say how long the link may wait and judge the handshake, lease and
//!   keep-alive deadlines when the loop hands them the time; the loop keeps
//!   none of its own.
//! - outbound is transparent: each send of the session resolves the link's
//!   place and writes on the link's own `BoxedLinkDriver`.
//!
//! R2915 — the loop used to live in `wz-session-lwip`, typed on lwIP's link
//! and UDP driver, so no MCU profile could run a session over any other
//! network stack. zenoh-pico's Zephyr port runs its session over Zephyr's
//! own BSD sockets, which a wz Zephyr profile could not do without writing a
//! second copy of this loop. The loop now names only what it needs from a
//! link — [`SessionDatagramLink`] — and each network stack implements that
//! seam (over lwIP, the engine's own link over `wz_session_lwip::datagram::LwipDatagram`).

#[cfg(not(feature = "session-slot"))]
use alloc::rc::Rc;
#[cfg(feature = "session-slot")]
use core::cell::{Cell, UnsafeCell};
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
use core::mem::ManuallyDrop;
use core::mem::MaybeUninit;
use core::net::SocketAddr;
#[cfg(feature = "session-slot")]
use core::ops::{Deref, DerefMut};
#[cfg(not(feature = "session-slot"))]
use core::ptr::NonNull;

#[cfg(feature = "session-slot")]
use critical_section::Mutex;
use wz_runtime_core::TimeSource;
use wz_session_core::caps;
use wz_session_core::close_confirm::CloseAsks;
use wz_session_core::drive::new_session_engine_in;
use wz_session_core::drive::SessionEngine;
#[cfg(any(
    not(all(feature = "session-slot", feature = "reassembly")),
    feature = "hears-parts"
))]
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::driver_loop::{DriverOutcome, EventSink};
use wz_session_core::face_read::{FaceRead, FaceRx, ReadInput, TakeEnd};
use wz_session_core::link::BoxedLinkDriver;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::link::HeapRefused;
use wz_session_core::link::LostCause;
#[cfg(feature = "serial")]
use wz_session_core::locator_grammar::{
    write_serial_address_with_config, SerialAddress, SerialOptions, SERIAL_SCHEME,
};
#[cfg(feature = "unixpipe")]
use wz_session_core::locator_grammar::{write_unixpipe_path_with_config, UNIXPIPE_SCHEME};
use wz_session_core::peer_row::PeerCommon;
use wz_session_core::session_actions::{ReadClock, Receipt};
use wz_session_core::session_fsm_unicast::SessionFsmUnicastEvent;
#[cfg(feature = "dtls")]
use wz_session_core::session_fsm_unicast::SessionFsmUnicastState;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::text_out::{FixedText, TextOut};
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::stream_link::Taken;
use wz_session_core::unicast_rx::{RxReassembly, UnicastRx};
use wz_session_core::unicast_transport::{InputTurn, UnicastTransport};

#[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
use crate::reassembly_rx::{PoolStorage, ReassemblyArena, MCU_REASSEMBLY_SLOTS};
#[cfg(feature = "reassembly")]
use {crate::reassembly_rx::MCU_REASSEMBLY_SLOT_SIZE, wz_session_core::face_rejoin::FaceRejoin};
#[cfg(all(feature = "reassembly", not(feature = "reassembly-slots")))]
use {
    wz_session_core::chain_staging::{BuildsOwnStorage, HeapStaging},
    wz_session_core::sn::PEER_CHANNELS,
};

use crate::session_runtime::{EntropyOf, SessionEntropy, SessionHandle};
use crate::sync::LockKind;
use crate::{yield_now, ClockSource, CoopRuntime, CoopTime};
// What spawns a session's task onto a local set: the router's spawn off the fixed-memory profile,
// and the pump's on it.
#[cfg(any(feature = "reassembly", feature = "session-slot"))]
use crate::{CoopLocalJoinHandle, CoopLocalSet};

/// Where a link's close stands after one of its turns ([`SessionDatagramLink::close_turn`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseTurn {
    /// The link wrote all it held, or gave up on its stack: its stream's sending half has ended.
    Ended,
    /// The link still owes its stack bytes, and gives up on it at `due_us`, on the clock of whoever
    /// closes it, unless the stack takes some of them before then.
    Owes {
        /// When the link's close gives up, unless its stack takes bytes first.
        due_us: u64,
    },
    /// As [`Self::Owes`], of a link no turn of whose close reads its peer, a datagram socket's: what
    /// that one sends stays with the stack, so a wait for it would end at once each time.
    OwesUnheard {
        /// As of [`Self::Owes`].
        due_us: u64,
    },
    /// The link wrote all it held and its stream's sending half has ended; its reader reads and
    /// lets go of what its peer still sends until the peer's end of the stream, or until the link's
    /// stack holds nothing more for the peer and the peer was silent for longer than a live one is
    /// ([`SessionDatagramLink::read_out_turn`]), and lets go of it at `due_us`. A
    /// connection let go of with its peer's bytes unread is reset by its stack, which discards
    /// what it had not yet delivered of the link's own (RFC 1122, 4.2.2.13), as the peer's next send
    /// to one let go of does; the peer's own stack may discard what its program had not read too, as
    /// Windows's does. Its reader is told so as well of a link that another thread is in a send on, which
    /// this turn reached nothing of: a later one may.
    Reads {
        /// When the link lets go of its peer, unless it hears of it first.
        due_us: u64,
    },
    /// The turn did nothing: the link's session asked its peer through it, and the turn needs what it
    /// asked, or what it is answered by. The session takes it again with that
    /// ([`SessionDatagramLink::asking_turn`]), so a close that asks nothing makes neither.
    Asks,
    /// The link's place is held by another thread now, so this turn reached nothing of it: a
    /// later turn may, and the place's holder closes it whole as it lets go if none does. A view of a
    /// face's place answers it (`crate::faces::SiteWire`); a link itself does to its reader, where
    /// another receive runs on it, or where a send on it holds it still at the limit of the close.
    Held,
}

/// The clock's reading of a turn that ends a close at the limit of the whole close
/// ([`SessionDatagramLink::close_turn`]), past every due a link keeps: a peer that lived then and had
/// not ended its stream did not read it to the end. `u64::MAX` ends one that waits for nothing, or
/// for nothing more, which says nothing of its peer.
///
/// What a link keeps of a close that ended lies above it, in the low half of its word
/// (`StreamState::end_unacknowledged`).
pub const CLOSE_OVER_US: u64 = !(u32::MAX as u64) - 1;

/// How long a turn that reads a closing link's peer out waits for its input at most
/// ([`SessionDatagramLink::read_out_turn`]), in microseconds: what its caller counts for one where
/// no clock moved in it ([`CloseClock::waited`]).
pub const READ_OUT_TICK_US: u64 = crate::udp_link::SERVICE_WAIT_MS as u64 * 1_000;

/// The clock a close's turns are read on ([`CloseTurn`]), in microseconds from naught at the
/// close's first turn: how far the clock under it went since, which is the session's, or, of a
/// link that reaches none, the time its stack says its waits took. A wait's bound is no measure of
/// it, since what a peer sends or takes ends a wait early and a platform may end one late.
///
/// The clock under it can stand still for the whole close (a program's time base, which no call of
/// the program's moves while the program waits in its close), and a due read off it alone would
/// never come: so the waits made since it last moved are counted ([`Self::waited`]), and dropped
/// as it moves again, whose step holds their time. A reading is never less than the one before.
#[derive(Clone, Copy, Debug, Default)]
pub struct CloseClock {
    /// The clock under this one at the close's first turn.
    began_us: u64,
    /// That clock as last read.
    seen_us: u64,
    /// The waits counted since it read so first.
    stood_us: u64,
    /// The last reading.
    now_us: u64,
}

/// How many times in the lease a peer said the close that waits for it looks whether it was silent for
/// all of it: nothing tells of a byte the peer's stack took, so each look hears of those since the one
/// before, and a peer that falls silent is waited for at most that part of its lease past it.
const SILENCE_LOOKS: u64 = 64;

/// How long a close may rest without hearing of a peer that is given `silence_us` to be silent in.
pub const fn hears_within_us(silence_us: u64) -> u64 {
    let us = silence_us / SILENCE_LOOKS;
    if us < CloseClock::TICK_US {
        CloseClock::TICK_US
    } else {
        us
    }
}

impl CloseClock {
    /// The least a wait between two turns counts: a millisecond, the shortest wait a platform
    /// that counts in milliseconds makes, as a look is.
    pub const TICK_US: u64 = 1_000;

    /// The clock of a close whose first turn is made as the clock under it reads `clock_us`.
    pub const fn begun_at(clock_us: u64) -> Self {
        Self {
            began_us: clock_us,
            seen_us: clock_us,
            stood_us: 0,
            now_us: 0,
        }
    }

    /// The reading as the clock under this one reads `clock_us`.
    // Out of line: one body for every close, none of which a call's cost matters to.
    #[inline(never)]
    pub fn at(&mut self, clock_us: u64) -> u64 {
        if clock_us != self.seen_us {
            self.seen_us = clock_us;
            self.stood_us = 0;
        }
        let gone_us = clock_us.saturating_sub(self.began_us);
        self.now_us = self.now_us.max(gone_us.saturating_add(self.stood_us));
        self.now_us
    }

    /// The last reading.
    pub const fn now_us(&self) -> u64 {
        self.now_us
    }

    /// A wait of `bound_us` was made since the last reading, counted, at least a tick, where the
    /// clock under this one does not move in it: how long one took that something ended early is
    /// told by that clock alone, and a wait that ends at once each time still ends the close.
    #[inline]
    pub fn waited(&mut self, bound_us: u64) {
        self.stood(bound_us.max(Self::TICK_US));
    }

    /// `us` passed since the last reading that the clock under this one may not have told.
    fn stood(&mut self, us: u64) {
        self.stood_us = self.stood_us.saturating_add(us);
    }
}

/// The [`CloseClock`] of a close that rests until something comes: while the clock under it stands
/// still it goes by what the rests took on the host's, since one that something ended says by its bound
/// nothing of that. Counted a tick each instead, a peer that speaks without pause would have the close
/// give up on it while it lives, and one that takes a little now and then would hold it for many times
/// what it is given. Of a host that tells no time each such rest is counted so: no program moves the
/// clock of such an image.
pub struct RestClock {
    clock: CloseClock,
    host_us: fn() -> Option<u64>,
    /// The host's time as the last rest was counted.
    counted_us: Option<u64>,
}

impl RestClock {
    /// The clock of a close whose first turn is made as the clock under it reads `clock_us`, on a host
    /// whose time `host_us` tells, where it does.
    pub fn begun_at(clock_us: u64, host_us: fn() -> Option<u64>) -> Self {
        Self {
            clock: CloseClock::begun_at(clock_us),
            host_us,
            counted_us: host_us(),
        }
    }

    /// [`CloseClock::at`].
    pub fn at(&mut self, clock_us: u64) -> u64 {
        self.clock.at(clock_us)
    }

    /// A rest bounded at `bound_us` ended, something having come where `came`.
    #[inline(never)]
    pub fn rested(&mut self, bound_us: u64, came: bool) {
        let now_us = (self.host_us)();
        match (self.counted_us, now_us) {
            // With what the turn before the rest took.
            (Some(counted_us), Some(now_us)) => self.clock.stood(now_us.saturating_sub(counted_us)),
            _ => self.clock.waited(if came { 0 } else { bound_us }),
        }
        self.counted_us = now_us;
    }
}

/// What a holder of a face's place asks of the link with no step of it: whether a write it left is
/// owed, a write of what the link owes, and its close's turns. A place keeps its link behind this
/// table alone (`crate::faces::WireParts`), so a link of a closed set is reached by its place
/// through these entries and the rest of [`SessionDatagramLink`] (the receive among it) is reached
/// by no table. Every link answers it from [`SessionDatagramLink`]; nothing implements it by hand.
pub trait LinkReadiness {
    /// [`SessionDatagramLink::owes_write_if_free`].
    #[cfg(wz_link_owes)]
    fn fact_owes_write_if_free(&self) -> Option<bool>;

    /// [`SessionDatagramLink::write_owed_now`].
    #[cfg(wz_link_owes)]
    fn fact_write_owed_now(&self) -> Result<(), LostCause>;

    /// [`SessionDatagramLink::read_ahead`].
    #[cfg(wz_link_owes)]
    fn fact_read_ahead(&self, by: ReadBy<'_>) -> Option<bool>;

    /// [`SessionDatagramLink::take_back`].
    #[cfg(wz_link_owes)]
    fn fact_take_back(&self, store: &dyn InputStore) -> bool;

    /// [`SessionDatagramLink::holds_input`].
    #[cfg(any(wz_link_owes, wz_waits_in_call))]
    fn fact_holds_input(&self) -> bool;

    /// [`SessionDatagramLink::peer_counts`].
    #[cfg(wz_link_owes)]
    fn fact_peer_counts(&self) -> Option<PeerCounts>;

    /// [`SessionDatagramLink::wake_on_input`]. The provided form is a link's that is told of
    /// nothing.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn fact_wake_on_input(&self, waker: &core::task::Waker) {
        let _ = waker;
    }

    /// [`SessionDatagramLink::close_turn`], taken by the drain of a session's links side by side
    /// alone: a build whose every table holds one face has no drain
    /// (`crate::faces::FacePlaces::closes_side_by_side`), and no entry here for it.
    #[cfg(any(test, wz_closes_by_turns))]
    fn fact_close_turn(&self, now_us: u64) -> CloseTurn;

    /// [`SessionDatagramLink::read_out_turn`], beside that drain.
    #[cfg(any(test, wz_closes_by_turns))]
    fn fact_read_out_turn(&self, now_us: u64) -> CloseTurn;

    /// [`SessionDatagramLink::asking_turn`], beside that drain.
    #[cfg(any(test, wz_closes_by_turns))]
    fn fact_asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn;

    /// [`SessionDatagramLink::step_due_ms`].
    #[cfg(wz_link_steps)]
    fn fact_step_due_ms(&self) -> Option<u64>;

    /// [`SessionDatagramLink::keeps_timer`].
    #[cfg(wz_link_steps)]
    fn fact_keeps_timer(&self) -> bool;
}

impl<T: SessionDatagramLink> LinkReadiness for T {
    #[cfg(wz_link_owes)]
    fn fact_owes_write_if_free(&self) -> Option<bool> {
        self.owes_write_if_free()
    }

    #[cfg(wz_link_owes)]
    fn fact_write_owed_now(&self) -> Result<(), LostCause> {
        self.write_owed_now()
    }

    #[cfg(wz_link_owes)]
    fn fact_read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        self.read_ahead(by)
    }

    #[cfg(wz_link_owes)]
    fn fact_take_back(&self, store: &dyn InputStore) -> bool {
        self.take_back(store)
    }

    #[cfg(any(wz_link_owes, wz_waits_in_call))]
    fn fact_holds_input(&self) -> bool {
        self.holds_input()
    }

    #[cfg(wz_link_owes)]
    fn fact_peer_counts(&self) -> Option<PeerCounts> {
        self.peer_counts()
    }

    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn fact_wake_on_input(&self, waker: &core::task::Waker) {
        self.wake_on_input(waker);
    }

    #[cfg(any(test, wz_closes_by_turns))]
    fn fact_close_turn(&self, now_us: u64) -> CloseTurn {
        self.close_turn(now_us)
    }

    #[cfg(any(test, wz_closes_by_turns))]
    fn fact_read_out_turn(&self, now_us: u64) -> CloseTurn {
        self.read_out_turn(now_us)
    }

    #[cfg(any(test, wz_closes_by_turns))]
    fn fact_asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        self.asking_turn(asks, now_us)
    }

    #[cfg(wz_link_steps)]
    fn fact_step_due_ms(&self) -> Option<u64> {
        self.step_due_ms()
    }

    #[cfg(wz_link_steps)]
    fn fact_keeps_timer(&self) -> bool {
        self.keeps_timer()
    }
}

/// What a take leaves its walk ([`LinkSession::take_input_now`]): the unit it walked, the link's
/// until the next take or the walk's end lets go of it, whether it left a record there for its sink
/// to hand ([`TakeEnd::Record`]) or was not read at all, and, of a take that let go of one and
/// brought none, whether the link said it holds more, so its walk asks it nothing again. A walk that
/// takes nothing (`face_read::ThroughInput::Serve`) finds neither, and asks.
#[derive(Debug, Default)]
pub struct TakeRest {
    unit: Option<HeldUnit>,
    record: bool,
    unread: bool,
    /// The unit was walked for the ends at its front, past a read that goes no further
    /// ([`EventSink::takes_ends`]): the walk takes none behind it.
    last: bool,
    more: Option<bool>,
    /// Whose walk it is.
    by: WalkedBy,
}

impl TakeRest {
    /// Nothing held yet, of a walk of the reader `by`.
    pub const fn walked_by(by: WalkedBy) -> Self {
        Self {
            unit: None,
            record: false,
            unread: false,
            last: false,
            more: None,
            by,
        }
    }

    /// The unit held of the last take, the link's until it is let go of, and whether it was not read
    /// at all: what a walk that ended at a record goes on by ([`Self::of`]).
    pub const fn unit(&self) -> (Option<HeldUnit>, bool) {
        (self.unit, self.unread)
    }

    /// What [`Self::unit`] was read of: a unit a record was left in, or one `unread`, of a walk of the
    /// reader `by`.
    pub const fn of(unit: Option<HeldUnit>, unread: bool, by: WalkedBy) -> Self {
        Self {
            unit,
            record: unit.is_some() && !unread,
            unread,
            last: false,
            more: None,
            by,
        }
    }

    /// Have the walk this is of, which took nothing yet, go on from what [`Self::unit`] was read of.
    // Out of line: a walk goes on from a record alone, and what it puts here lies in the walk's frame.
    #[inline(never)]
    pub fn go_on(&mut self, unit: Option<HeldUnit>, unread: bool) {
        self.record = unit.is_some() && !unread;
        self.unit = unit;
        self.unread = unread;
    }
}

/// A unit of a link's input its session holds ([`SessionDatagramLink::next_unit`]): where the link
/// keeps its bytes until the session is done with it ([`SessionDatagramLink::unit_over`]).
#[derive(Debug, Clone, Copy)]
pub struct HeldUnit {
    bytes: core::ptr::NonNull<[u8]>,
    used: usize,
}

impl HeldUnit {
    /// The unit `bytes`, which takes `used` bytes of the link's input with what frames it: the
    /// link's own to say and to pass over, 0 for a link that passes over its units whole.
    ///
    /// # Safety
    /// `bytes` lie where they are, unwritten, until the link is told the unit is over
    /// ([`SessionDatagramLink::unit_over`]) or is dropped.
    pub const unsafe fn at(bytes: &[u8], used: usize) -> Self {
        Self {
            bytes: core::ptr::NonNull::from_ref(bytes),
            used,
        }
    }

    /// The unit's bytes, where the link holds them.
    ///
    /// # Safety
    /// The unit's link stands, and is not told the unit is over while the bytes are read.
    pub const unsafe fn bytes<'u>(self) -> &'u [u8] {
        // SAFETY: by the unit's maker, for as long as the caller reads them.
        unsafe { self.bytes.as_ref() }
    }

    /// How much of the link's input the unit takes ([`Self::at`]).
    pub(crate) const fn used(self) -> usize {
        self.used
    }
}

/// What a link does with the unit its session held ([`SessionDatagramLink::unit_over`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterUnit {
    /// The unit is passed over: a place of its stack's own the link read the unit in is the stack's
    /// again.
    Passed,
    /// The unit stays, and is the next unit again, before any other.
    Keep,
}

impl AfterUnit {
    /// What the link does with a unit whose dispatch stopped `short` of its end or read it whole.
    const fn kept(short: bool) -> Self {
        if short {
            Self::Keep
        } else {
            Self::Passed
        }
    }
}

/// What the reader of a link does once its walk of the link is over, which says who may find the input
/// the link knows nothing of: a socket that hands over one unit a read says nothing of those behind
/// it, so a link that read one knows neither that more waits nor that none does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WalkedBy {
    #[cfg(any(test, wz_readers_wait))]
    waits_next: bool,
    #[cfg(feature = "session-unicast-accept")]
    awaited: bool,
}

impl WalkedBy {
    /// A reader that says nothing of what it does next, as a step of the program's, which returns
    /// with what is there read: what the link does not know its walk reads for.
    pub const READER: Self = Self {
        #[cfg(any(test, wz_readers_wait))]
        waits_next: false,
        #[cfg(feature = "session-unicast-accept")]
        awaited: false,
    };

    /// A reader whose next act on the link, where the link tells of no input, is a wait on its socket
    /// that input already there ends at once (a level-triggered one), or a read of it. What the link does
    /// not know may be left to that wait: none is lost by it.
    #[cfg(any(test, wz_readers_wait))]
    pub const WAITER: Self = Self {
        waits_next: true,
        #[cfg(feature = "session-unicast-accept")]
        awaited: false,
    };

    /// The same reader, `awaited` saying whether another link it reads waits for a receive buffer of
    /// the pool they share (`SessionDatagramLink::waits_for_buffer`): the walk then ends where its link
    /// gives its buffer back, so the reader turns to the one that waits before this one takes a buffer
    /// again. Gone on with, a link whose peer keeps sending would take the buffer it just gave back,
    /// and the other would find none for as long as that peer sends.
    #[cfg(feature = "session-unicast-accept")]
    #[must_use]
    pub const fn awaited(mut self, awaited: bool) -> Self {
        self.awaited = awaited;
        self
    }

    /// Whether the walk ends where its link gives its buffer back ([`Self::awaited`]).
    #[cfg(feature = "session-unicast-accept")]
    pub(crate) const fn leaves_buffer(self) -> bool {
        self.awaited
    }

    /// Never: the links of a session that only dials hold their buffers for their life.
    #[cfg(not(feature = "session-unicast-accept"))]
    pub(crate) const fn leaves_buffer(self) -> bool {
        false
    }

    /// Whether the reader waits on the link's socket next ([`Self::WAITER`]).
    #[cfg(any(test, wz_readers_wait))]
    pub const fn waits_next(self) -> bool {
        self.waits_next
    }
}

/// What a stream's stack counts of its peer, each a count that wraps
/// (`SessionDatagramLink::peer_counts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerCounts {
    /// The bytes sent that the peer's stack acknowledged.
    pub acked: u32,
    /// The bytes that came from the peer, read here or not.
    pub came: u32,
    /// How many bytes the stack was handed for the peer and the peer has yet to acknowledge: once
    /// [`Self::acked`] grew by them, the peer has all it was sent until now.
    pub held: u32,
}

#[cfg(wz_link_owes)]
wz_session_core::thin_fn_mut! {
    /// What an [`InputStore`] lends its room to, which answers how many bytes of it it wrote.
    pub struct OnRoom: FnMut(room: &mut [u8]) -> usize;
}

/// Where the input of a link waits that its own buffer has no room for, while the thread that reads
/// the link waits for something else and reads it on meanwhile ([`ReadBy::Reader`]): one link's part of
/// a store its session keeps. What is kept comes back in the order it was read
/// ([`SessionDatagramLink::take_back`]).
#[cfg(wz_link_owes)]
pub trait InputStore {
    /// Lend `read` the room behind what is kept of the link, `least` bytes of it or more, and keep as
    /// many as it answers it wrote: a unit of its own where `apart`, one with the bytes before them
    /// where not. A store that knows the longest unit the peer sends lends no less than that where it
    /// is under `least`. Whether there was so much room, `read` left uncalled where there was none.
    fn keep(&self, least: usize, apart: bool, read: OnRoom<'_>) -> bool;

    /// Move the first bytes kept of the link into `room`, of one unit kept apart or of one read
    /// alone: how many, and whether more of the link's are kept.
    fn give(&self, room: &mut [u8]) -> (usize, bool);
}

/// A test's store of one link's input, of `most` bytes, each unit kept apart one of its own. It holds
/// what it keeps in itself, as the links it is read into are tested without a heap too.
#[cfg(all(test, wz_link_owes))]
pub(crate) struct KeptInput {
    kept: core::cell::RefCell<KeptUnits>,
    most: usize,
}

/// What a [`KeptInput`] keeps: the bytes of its units in the order they came, and how long each is.
#[cfg(all(test, wz_link_owes))]
struct KeptUnits {
    bytes: [u8; KeptInput::MOST_BYTES],
    lengths: [usize; KeptInput::MOST_UNITS],
    units: usize,
}

#[cfg(all(test, wz_link_owes))]
impl KeptInput {
    /// The most bytes a test's store may be made of.
    const MOST_BYTES: usize = 1 << 12;
    /// The most units a test may have kept at once: one more ends the test.
    const MOST_UNITS: usize = 64;

    pub(crate) fn of(most: usize) -> Self {
        assert!(most <= Self::MOST_BYTES, "a store of {most} bytes");
        Self {
            kept: core::cell::RefCell::new(KeptUnits {
                bytes: [0; Self::MOST_BYTES],
                lengths: [0; Self::MOST_UNITS],
                units: 0,
            }),
            most,
        }
    }

    /// How many units are kept.
    #[cfg(feature = "keeps-rest")]
    pub(crate) fn units(&self) -> usize {
        self.kept.borrow().units
    }
}

#[cfg(all(test, wz_link_owes))]
impl InputStore for KeptInput {
    fn keep(&self, least: usize, _apart: bool, mut read: OnRoom<'_>) -> bool {
        let mut kept = self.kept.borrow_mut();
        let KeptUnits {
            bytes,
            lengths,
            units,
        } = &mut *kept;
        let held: usize = lengths[..*units].iter().sum();
        let room = &mut bytes[held..self.most];
        if room.len() < least {
            return false;
        }
        let got = read.call(room);
        if got != 0 {
            lengths[*units] = got;
            *units += 1;
        }
        true
    }

    fn give(&self, room: &mut [u8]) -> (usize, bool) {
        let mut kept = self.kept.borrow_mut();
        let KeptUnits {
            bytes,
            lengths,
            units,
        } = &mut *kept;
        if *units == 0 {
            return (0, false);
        }
        let gave = lengths[0].min(room.len());
        room[..gave].copy_from_slice(&bytes[..gave]);
        bytes.copy_within(gave.., 0);
        lengths[0] -= gave;
        if lengths[0] == 0 {
            lengths.copy_within(1.., 0);
            *units -= 1;
        }
        (gave, *units != 0)
    }
}

/// Who reads a link ahead of its next step ([`SessionDatagramLink::read_ahead`]).
#[cfg(wz_link_owes)]
#[derive(Clone, Copy)]
pub enum ReadBy<'s> {
    /// A send that waits for its link's room, which reads only a link no other thread may.
    Sender,
    /// The thread that holds the link's read, a unit of the link handed to it or none: what the link's
    /// own buffer has no room for goes to the store.
    Reader(&'s dyn InputStore),
}

/// What the drive loop needs from a network stack: advance its input path,
/// and hand over the next inbound datagram.
///
/// The OUTBOUND half is not here. It is the link's
/// [`wz_session_core::link::BoxedLinkDriver`], which lives inside the
/// session's action bundle and is reached by the FSM action methods, not by
/// the loop. One object usually implements both.
pub trait SessionDatagramLink: LinkReadiness {
    /// Advance the stack's input path by one pass. A stack the loop must
    /// pump (lwIP `NO_SYS`, polled from this thread) does its work here; one
    /// whose input runs on its own thread or ISR does nothing.
    fn service(&self);

    /// [`Self::service`], told how long the loop can do without it: `max_wait_us` is the time
    /// until anything the session or its runtime has to do falls due (a handshake, lease or
    /// keep-alive deadline, a registered timer), in microseconds, and `u64::MAX` when nothing
    /// does. A link that
    /// can sleep until then (a socket that blocks) may wait up to that long for a datagram
    /// instead of for one tick, and the loop wakes for no more than what is due.
    ///
    /// The provided form ignores it, which is right for a link that is pumped from here (lwIP
    /// polls its stack on every pass) and for every link that has not said it can do better.
    /// A link that waits longer than a tick is only right when it is the only thing the loop
    /// waits on: another session's socket is not looked at while this one blocks, so a link
    /// takes the permission to wait from its image (the stack's idle wait) and not from this
    /// number alone.
    fn service_within(&self, max_wait_us: u64) {
        let _ = max_wait_us;
        self.service();
    }

    /// Whether this link makes use of the time until something falls due
    /// ([`Self::service_within`]). The loop works that time out only for a link that does: it is a
    /// clock read and the session's deadlines every pass, which a link that waits the tick
    /// regardless would spend for nothing. A link answers `false` until it has been given leave to
    /// wait longer, so an image that has not asked runs the code it always ran.
    fn uses_wake_budget(&self) -> bool {
        false
    }

    /// Hands this link to `keep`, which keeps it where a set holds a link it did not open
    /// (`HoldsLink::hold`). The provided form calls `keep`; a link type of which no value exists
    /// answers with no body, so no image compiles the holding of one. That holding declares a
    /// cell written with the link, and an unoptimised build keeps, for a type with no value, the
    /// compiler's message naming the type by its crate's path.
    fn kept_by<R>(self, keep: impl FnOnce(Self) -> R) -> R
    where
        Self: Sized,
    {
        keep(self)
    }

    /// The next unit of the link's input, WHERE THE LINK HOLDS IT, read of its stack as far as the
    /// unit's end where none lies whole in the link: a datagram, or a stream's batch. `None` when
    /// nothing is queued, and while the session holds a unit already. A link has one peer, fixed
    /// once known (`wz_session_core::datagram_peer`): an initiator's from its dial, an acceptor's
    /// from the first `InitSyn` it takes, bound before the unit is handed, so what the session
    /// sends goes to the peer. A datagram from anyone else never reaches the session and moves none
    /// of its replies.
    ///
    /// The one receive of a link, as zenoh-pico's link reads into its transport's buffer and
    /// nowhere else (`vendor/zenoh-pico/src/link/link.c` @
    /// `size_t _z_link_recv_zbuf(const _z_link_t *link, _z_zbuf_t *zbf, _z_slice_t *addr) {`):
    /// the bytes lie where the link read them until the session is done with them
    /// ([`Self::unit_over`]), so nothing is copied and no datagram is lost for want of room for a
    /// copy. The session may send on the link meanwhile.
    fn next_unit(&self) -> Option<HeldUnit>;

    /// The session is done with `unit`, the one [`Self::next_unit`] handed it last, and the link
    /// passes over it or keeps it as `after` says: whether the link holds input the next unit is
    /// read of without a wait ([`Self::holds_input`]).
    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool;

    /// The session is done with `unit` and reads on: it is passed over, and the next unit is handed
    /// as [`Self::next_unit`] hands it, where the link holds input. A link that reads the front behind a
    /// unit to pass over it hands what it read there, so each front is read once. With no unit to
    /// hand, whether the session reads on all the same: the link holds input, as
    /// [`Self::unit_over`] answers it, or it ended in that read, which the next read finds
    /// ([`Self::lost`]).
    ///
    /// `by` says whose walk it is: a link that does not know whether its socket holds more may leave that
    /// to the wait of a reader that waits on the socket next, and then answers that it holds none. The
    /// provided form reads on whoever walks it.
    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        let _ = by;
        if !self.unit_over(unit, AfterUnit::Passed) {
            return Err(false);
        }
        self.next_unit()
            .ok_or_else(|| self.holds_input() || self.lost().is_some())
    }

    /// Hand the next unit to `f` where the link holds it, passed over once `f` returns; `false` when
    /// nothing is queued.
    fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        let Some(unit) = self.next_unit() else {
            return false;
        };
        // SAFETY: the unit is over once they are read, below.
        f(unsafe { unit.bytes() });
        self.unit_over(unit, AfterUnit::Passed);
        true
    }

    /// Whether the link under the session is gone, and how: a stream whose peer
    /// closed it or whose socket failed. Asked once a step finds nothing to
    /// receive, so what was queued before the end is read first; the loop then
    /// tells the session, which closes. The provided form answers `None`: a
    /// datagram link has no connection to lose, and its peer's silence is the
    /// lease's to judge.
    fn lost(&self) -> Option<LostCause> {
        None
    }

    /// Whether the last [`Self::next_unit`], which handed none, read more of a unit that is not whole
    /// yet: the peer speaks, and its lease counts from it, though the session has nothing to read.
    /// Told once. The provided form answers `false`: a datagram comes whole.
    fn part_came(&self) -> bool {
        false
    }

    /// What the link holds so far of the unit [`Self::part_came`] told of, without what frames it, where
    /// its bytes read before they are all there: lent until the link's next receive, and not a unit it is
    /// to be told is over. The provided form answers none, as a link does whose framing says what a unit
    /// is once it is whole.
    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        None
    }

    /// Whether the link holds input the next step reads without a wait: a whole batch read
    /// together with the one before it, a datagram read while the loop waited, which a wait on
    /// the stack would not see (`input_wait`, the heap profile's), or what the program queued on
    /// a link of its own transport, which no system tells the program of. A link that cannot read
    /// it until another gives a buffer back holds none (`waits_for_buffer`).
    fn holds_input(&self) -> bool {
        false
    }

    /// Whether the link has input waiting in its stack that it cannot read: it receives into a
    /// pool of buffers its session's links share, holds none, and every one is held by another
    /// link for something of its own. A wait on its input would end at once and the step
    /// that follows would read nothing, so its owner leaves it out of the wait; the step that
    /// gives a buffer back is woken by the holder's own input, and the link is waited on again
    /// once a buffer is free. A `udp/` port's link answers so as well while a new source its
    /// read took off the socket it shares with the port waits for the port's accept, which no
    /// wait on the socket finds: its owner gathers a wait anew, which asks the port. The provided
    /// form answers `false`: a link that receives into a buffer of its own always can. Only a
    /// build that accepts links has pools.
    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        false
    }

    /// Whether input of the link's peer may wait where the link's last read could not look, so a
    /// read that found nothing does not tell the peer silent: its pool had no buffer to read into
    /// and has none still, or the socket it shares with its port is not read to its end. A new
    /// source that waits for the port ([`Self::waits_for_buffer`]) is none of it, as the link reads
    /// past one. The provided form answers `false`, as that one does.
    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        false
    }

    /// Whether the link put an end to another its peer had at the same address, which is not gone
    /// yet, as a `udp/` port's link of a peer that restarted there does: its session is not told
    /// established before, so the owner hears the old link's end first. The provided form answers
    /// `false`, for a link that shares its address with none.
    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        false
    }

    /// Whether the link owes its stack bytes of a frame it was already handed, which its next
    /// step writes as far as the stack takes them ([`Self::service`]). While it does, a wait its
    /// owner makes for the link's input must end on room as well (`LinkWait::input_or_room`),
    /// or the rest waits for the next input; while it owes nothing that wait is for input alone,
    /// so a link with room does not wake it. The provided form owes nothing: a link that writes
    /// each frame whole.
    #[cfg(wz_link_owes)]
    fn owes_write(&self) -> bool {
        false
    }

    /// [`Self::owes_write`] as a writer of the link tells it to its face's facts once it has let
    /// go of the link's send half: `None` while another holder has that half, which tells what
    /// its own write left as it lets go. `owes_write` answers such a link as owing, since a wait
    /// must not take for paid what that holder may still be writing; a teller that counted that
    /// answer as a write it left owed would count it past the mark that holder drains to, and the
    /// face would look owing after every byte left (`faces::SiteFacts::wrote`). The provided
    /// form answers [`Self::owes_write`]: a link whose answer does not hang on another holder.
    #[cfg(wz_link_owes)]
    fn owes_write_if_free(&self) -> Option<bool> {
        Some(self.owes_write())
    }

    /// Whether the stack took bytes of what the link owes it since this was last asked: what says
    /// of a link that owes that its peer reads, however slowly. A session's wait for the link's room
    /// counts from there. The provided form never owes, so it is never asked.
    #[cfg(wz_link_owes)]
    fn took_owed(&self) -> bool {
        false
    }

    /// What the link's stack counts of its peer (`StreamSocket::peer_counts`): what says of a link
    /// whose stack is full, and so takes nothing of what it is owed, that its peer reads, and of one
    /// no one reads that its peer sends. A call of the system on most stacks, so a session asks it as
    /// a wait for room begins and as it ends and where a lease ends, and in no send. The provided form
    /// cannot tell.
    #[cfg(wz_link_owes)]
    fn peer_counts(&self) -> Option<PeerCounts> {
        None
    }

    /// The link's peer has said nothing and taken nothing for `silent_us` as the link's close
    /// begins, which counts the peer's silence from there: told before the close's first turn, where a
    /// receive of the link and a send on it may be made both. What the peer said unread is read
    /// here, and a peer that did is heard now. The provided form has no peer to wait for.
    #[cfg(wz_link_owes)]
    fn silent_for(&self, silent_us: u64) {
        let _ = silent_us;
    }

    /// Write what the link owes its stack, as far as the stack takes it now, without waiting: what
    /// [`Self::service`] writes before it waits. A publish that finds every slot of its session's
    /// pool held asks it of every link, so a link whose stack has room by now gives its slot back
    /// without a step of its own. The provided form owes nothing. Only a build that accepts links
    /// has pools.
    ///
    /// The write's answer: the cause its stack failed it with, now or at a write before, as a
    /// socket's write answers; such a link writes nothing more of what it owes, and stands until
    /// its receive ends it, so a caller that waits for what it owes waits for nothing.
    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        Ok(())
    }

    /// Read what the link's stack holds, handing none of it over, before a wait for the link's room
    /// that nothing reads the link beside: a send of the session's one thread, or one made in a
    /// callback of the thread that holds the link's read (`by`), a unit of the link handed to it
    /// or none. The link's next step is handed all of it, in its order, what went to a store once it
    /// is taken back from there ([`Self::take_back`]). Whether the wait is to end on
    /// the link's input too, or `None` where the peer left, by a Close among what the link holds or by
    /// the stream's end: the link writes nothing more then, as one whose stack failed a write.
    /// Nothing is read of a link another thread may read. The provided form reads nothing: a link
    /// that does not tell its peer's leaving so.
    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        let _ = by;
        Some(false)
    }

    /// Take what the link was read of into `store` back into its buffer, as much as lies there, before
    /// a step that takes its input: whether that step may read the link as ever, which it may not where
    /// the buffer had no room now. The provided form reads nothing ahead, so nothing is to be taken.
    #[cfg(wz_link_owes)]
    fn take_back(&self, store: &dyn InputStore) -> bool {
        let _ = store;
        true
    }

    /// The link's service in the place of [`Self::service`] while its session leaves a query it was
    /// handed unread, having no room for its answer: what the link owes is written, what its peer sent
    /// behind that query is read, so that a peer that left is found, and the tick's wait is for the
    /// link's room and not for its input, which waits already. Answers whether bytes moved between the
    /// link and its peer since this was last asked, either way: what says that a peer nothing is read
    /// of lives. The provided form is the service, and cannot tell.
    #[cfg(all(wz_requests_stay, wz_link_owes))]
    fn serve_for_room(&self) -> bool {
        self.service();
        false
    }

    /// Whether what either end sends over the link may be lost on its way with nothing told to
    /// either, as a datagram socket's is: a dial of the endpoint is then not left to wait for an
    /// answer that may never come (`UnicastLink::ask_in_turns`). The provided form says it is not: a
    /// stream carries what it took or ends.
    fn loses_untold(&self) -> bool {
        false
    }

    /// One turn of the link's close, at `now_us` on the clock of whoever closes it, once its
    /// session staged its Close: the link writes what it owes as far as its stack takes it now,
    /// and ends its stream's sending half once nothing is left or its stack has taken none of it
    /// for its close's wait ([`wz_session_core::link::TxPipeline::close_wait_us`]). What its peer
    /// still sends is left to the link's reader ([`CloseTurn::Reads`], [`Self::read_out_turn`]),
    /// within the build's linger from the first turn
    /// ([`wz_session_core::caps::LINK_CLOSE_LINGER_US`]). The turns of
    /// several links are taken side by side, so a close of many waits for the slowest alone. The
    /// provided form has nothing to write and ends nothing: a link that writes each frame whole,
    /// whose stack its session's end lets go of.
    fn close_turn(&self, now_us: u64) -> CloseTurn {
        let _ = now_us;
        CloseTurn::Ended
    }

    /// One turn of the close by the link's reader, which reads the peer out
    /// ([`CloseTurn::Reads`]): made where a
    /// receive of the link may be, by a caller that holds what a receive is made under, once
    /// [`Self::close_turn`] answered [`CloseTurn::Reads`]. The turn writes on the link and ends it,
    /// so it is made under what keeps the session's sends on the link apart too. A link whose
    /// drop comes first is read out there. The provided form has no peer to read.
    ///
    /// This and [`Self::close_turn`] answer [`CloseTurn::Asks`] where the session's question went
    /// through the link and the turn needs it.
    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        let _ = now_us;
        CloseTurn::Ended
    }

    /// [`Self::close_turn`] ([`CloseAsks::Writes`]), or [`Self::read_out_turn`]
    /// ([`CloseAsks::Hears`]), of a link that answered one of them [`CloseTurn::Asks`], with what its
    /// session asked its peer ahead of its Close (`SessionLinkActions::end_question`): the reader's turn takes the peer's answer as it takes the
    /// peer's end, since the peer read all before it. The provided form hears no answer.
    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        match asks {
            CloseAsks::Hears(_) => self.read_out_turn(now_us),
            CloseAsks::Writes(_) => self.close_turn(now_us),
        }
    }

    /// Wait a tick of the link's service ([`READ_OUT_TICK_US`]) for what the peer still sends,
    /// between two turns that read it out ([`Self::read_out_turn`]): made where a receive of the
    /// link may be, and under nothing a send waits for. The provided form has no peer to wait for.
    fn wait_to_read_out(&self) {}

    /// The link's session established the lean transport (`transport-lowlatency`, zenoh's
    /// `TransportUnicastLowlatency`): every batch the link writes and reads from now on is framed
    /// as that transport frames it, on a stream behind a length of four bytes
    /// (`wz_session_core::stream_window::prefix_width`). Called while the session holds the unit
    /// that established it, before the link reads the front of the next one, so a unit the peer wrote behind it, read in the same read, is read in
    /// the framing it was written in. The provided form does nothing: a datagram, and a framing
    /// that frames its messages itself, carries a lean unit as it carries any.
    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {}

    /// Have `waker` woken as a reader of another link takes input of this one off a stack the two
    /// share (a `udp/` port's one socket), where no wait on this link's input ([`Self::input_wait`])
    /// ends for it: the link holds that input from then on ([`Self::holds_input`]). Woken at once
    /// where such input waits already. The provided form wakes none: a link whose input nobody else
    /// reads.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        let _ = waker;
    }

    /// What the link's OWNER waits on for its next input ([`LinkWaits::wait`]), from any thread
    /// and with nothing of the session held, for a link opened to be waited on that way: its
    /// [`Self::service`] then does not wait, so the loop that drives it never sleeps under its
    /// owner's lock. `None` for a link whose loop waits, which is every link that was not opened
    /// otherwise. The heap profile's: a slot image's loop is the only thing that drives its links.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// What a thread that does not drive the link waits on for room on its outbound side
    /// ([`LinkWaits::wait_room`]), with nothing of the session held: a sender that finds the
    /// session held by another, which may be waiting for room on this link up to
    /// `wait_before_close`, asks this instead of waiting for the session, so that a message it may
    /// drop is not held behind one it may not. `None` for a link that cannot tell, and for one
    /// whose ask for room answers at once (a datagram link, whose socket takes a datagram whole):
    /// a link over a device that waits for room forwards the device's handle. The heap profile's,
    /// as [`Self::input_wait`] is.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn room_wait(&self) -> Option<WaitOn> {
        None
    }

    /// How long, in milliseconds, until the link is to be stepped whatever input comes: when its
    /// stack's own next timer falls due (a QUIC connection's acknowledgement, loss and idle
    /// timers), `None` for a link with none. An owner that waits on the link's input
    /// (`Self::input_wait`) bounds its wait by it, as the link's own loop bounds its wait by
    /// the timer itself; the step that follows runs what came due.
    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Whether the link's stack may ever name such a time ([`Self::step_due_ms`]): asked once, as
    /// the link is placed, so the wait on a link that says it keeps no timer never asks for one. The
    /// provided form is a link that is asked each time.
    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        true
    }

    /// Whether the link carries the session's messages yet: a link whose own layer makes it first
    /// (a DTLS dial, whose handshake comes before the session's InitSyn) steps that making here
    /// without waiting, `Ok(false)` while it is under way and the cause once it failed. The
    /// session leaves its link's opening once it answers `Ok(true)`. The provided form is a link
    /// made from the start.
    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        Ok(true)
    }

    /// How long, in milliseconds, until the link is to be ended because the certificate chain its
    /// peer presented is no longer valid: 0 once it has expired, `None` for a link that ends at
    /// no date, which is every link but one over a secure channel told to close at its peer's
    /// expiry (`StreamSocket::expiry_left_ms`). The link's session asks it when the last answer
    /// has run out, never more than [`EXPIRY_LOOK_MAX_MS`] apart, and ends the link at 0
    /// ([`LinkSession::due_ms`]).
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        None
    }
}

/// Where a read a socket posted into its link's buffer stands, for a socket whose reads complete
/// into the buffer they are given after the call that posts them (a Windows socket on a completion
/// port, docs/size/win-budget/win-io-structure.md section 4): the link keeps its buffer where it is
/// while one is posted, and steps the link before any wait once one has completed. A socket whose
/// reads complete in the call answers [`PostedRead::None`] always.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostedRead {
    /// No read is posted: the link's buffer is its own.
    None,
    /// A read is posted and has not completed: the stack may write the buffer at any time.
    Pending,
    /// A read is posted and has completed: its bytes lie in the buffer, for the link's next read to
    /// take, and the stack writes nothing more there.
    Done,
}

/// What a wait on a link names: the link's handle in the stack that made it, a value copied into
/// a wait set that holds nothing of the link. A handle whose link has gone may name another by
/// the time it is waited on (a descriptor number a close freed for a new socket), so what a wait
/// on it answers is a hint, as every wake is: the step that follows looks again under the
/// session's lock.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOn {
    /// A socket of the platform's: a POSIX or Zephyr descriptor, a Windows `SOCKET`.
    Socket(usize),
    /// A link of the program's transport by its handle (`wz_session_core::app_link_table`'s
    /// `LinkHandle`), which is never reused: a wait on one whose link has gone answers at once.
    AppLink(u64),
    /// A wake the stack made for a session ([`LinkWaits::wake`]): ready once its waker is woken
    /// from any thread, and made quiet again by the wait that finds it so.
    Wake(usize),
    /// An event object a socket's readiness sets (a Windows socket's under `WSAEventSelect`):
    /// ready while it is set. A stack whose sockets set none cannot name it.
    Event(usize),
}

/// The bits of a packed [`WaitOn`] that name its kind ([`WaitOn::packed`]), above its value.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const WAIT_KIND_SHIFT: u32 = 61;

/// The bits of a packed [`WaitOn`] that hold its value.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const WAIT_VALUE: u64 = u64::MAX >> 3;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const _: () = assert!(WAIT_VALUE >> WAIT_KIND_SHIFT == 0 && (WAIT_VALUE << 3) >> 3 == WAIT_VALUE);

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl WaitOn {
    /// The handle as one word, which a row keeps where a wait over the rows reads it with no lock
    /// (`faces::SiteFacts::wait`): its kind in the three bits at the top, never all clear, and its
    /// value below. `None` for a value the word has no room for, which no stack's handle reaches
    /// (a descriptor's number, a handle of the program's or a pointer below 2^61).
    pub fn packed(self) -> Option<u64> {
        let (kind, value) = match self {
            WaitOn::Socket(value) => (1, u64::try_from(value).ok()?),
            WaitOn::AppLink(value) => (2, value),
            WaitOn::Wake(value) => (3, u64::try_from(value).ok()?),
            WaitOn::Event(value) => (4, u64::try_from(value).ok()?),
        };
        (value <= WAIT_VALUE).then_some((kind << WAIT_KIND_SHIFT) | value)
    }

    /// The handle a word [`Self::packed`] made holds; `None` for a word it never makes, the
    /// clear word among them.
    pub fn unpacked(word: u64) -> Option<Self> {
        let value = word & WAIT_VALUE;
        match word >> WAIT_KIND_SHIFT {
            1 => usize::try_from(value).ok().map(WaitOn::Socket),
            2 => Some(WaitOn::AppLink(value)),
            3 => usize::try_from(value).ok().map(WaitOn::Wake),
            4 => usize::try_from(value).ok().map(WaitOn::Event),
            _ => None,
        }
    }
}

/// A wake a stack makes once for a session ([`LinkWaits::wake`]): what a wait names it by, and
/// what makes it ready from any thread. Whoever holds its waker ends the session's next wait over
/// its links by waking it, as the program's word that its clock moved on does. The value owns what
/// the wake is made of: a stack whose waker counts nothing (a descriptor's number in the waker's
/// word) closes the wake's handles when this is dropped, so the session holds it after every
/// holder of a clone of its waker.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait SessionWake: Send + Sync {
    /// What a wait names the wake by.
    fn on(&self) -> WaitOn;

    /// Make the wake ready, from any thread.
    fn wake(&self);

    /// A waker that makes the wake ready, for a holder that keeps a `Waker` (a time base's watch,
    /// the bookkeeping that lowers a due time).
    ///
    /// # Safety
    /// No clone of the waker returned is woken, or dropped, after `self` is dropped: a waker that
    /// counts nothing writes to a handle that drop closes, whose number may by then name another.
    unsafe fn waker(&self) -> core::task::Waker;

    /// The wake as a holder past it may keep it, where its waker already owns what it wakes; the
    /// wake handed back where it does not, for the session to hold it under a count of its own.
    fn into_owning(self) -> Result<StackWake, Self>
    where
        Self: Sized,
    {
        Err(self)
    }
}

/// The sends that sleep on one bell ([`LinkWaits::bell`]), kept under a lock of who rings it. A wait
/// that finds the bell takes it from the others, so each that wakes rings it again until none of those
/// the ring was for is left.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Default)]
pub struct BellSleepers {
    /// How many times it was rung, wrapped round.
    rings: u32,
    /// How many sleep.
    asleep: u32,
    /// How many of those the last ring is still to wake.
    unrung: u32,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl BellSleepers {
    /// None asleep and nothing rung.
    pub const fn none() -> Self {
        Self {
            rings: 0,
            asleep: 0,
            unrung: 0,
        }
    }

    /// How many times it was rung: a sleep made after this was read sleeps past no ring where it
    /// stands unchanged.
    pub fn rings(&self) -> u32 {
        self.rings
    }

    /// Count a ring: whether any sleeps, for whom the caller makes the bell ready.
    #[must_use]
    pub fn ring(&mut self) -> bool {
        self.rings = self.rings.wrapping_add(1);
        self.unrung = self.asleep;
        self.asleep != 0
    }

    /// Count a send that is about to sleep: the rings so far, which [`Self::wakes`] is told.
    pub fn sleeps(&mut self) -> u32 {
        self.asleep = self.asleep.saturating_add(1);
        self.rings
    }

    /// Count out a send that slept since `rings`: whether the bell, which it took if it found it, is
    /// to be made ready again.
    #[must_use]
    pub fn wakes(&mut self, rings: u32) -> bool {
        self.asleep = self.asleep.saturating_sub(1);
        if self.rings != rings {
            self.unrung = self.unrung.saturating_sub(1);
        }
        self.owes_a_ring()
    }

    /// Whether one that slept as the bell was rung is still to wake, which a wait that took the bell
    /// and is counted in no sleep here rings again for.
    #[must_use]
    pub fn owes_a_ring(&self) -> bool {
        self.unrung != 0
    }
}

/// A wake whose waker owns what it wakes (a count of its own, as `Arc`'s waker keeps): what a
/// stack whose wake is not a handle of the system's makes. Any clone of its waker may outlive it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct StackWake {
    /// What a wait names the wake by.
    pub on: WaitOn,
    /// What makes the wake ready.
    pub waker: core::task::Waker,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl SessionWake for StackWake {
    fn on(&self) -> WaitOn {
        self.on
    }

    fn wake(&self) {
        self.waker.wake_by_ref();
    }

    unsafe fn waker(&self) -> core::task::Waker {
        self.waker.clone()
    }

    // Its waker owns what it wakes, so it needs no count beside it.
    fn into_owning(self) -> Result<StackWake, Self> {
        Ok(self)
    }
}

/// One entry of a wait over several links ([`LinkWaits::wait`]): the link, and whether the wait
/// ends on its input, on its room, or on either. A link that owes its stack the rest of a frame
/// (`SessionDatagramLink::owes_write`) is waited on for both, so the rest is written as soon as
/// the stack takes it; one that owes nothing for its input alone, so a link with room does not
/// wake its owner; one whose close drains it for its room alone
/// ([`SessionDatagramLink::close_turn`]), so input its peer still sends, which nothing reads any
/// more, does not wake its closer.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkWait {
    /// The link waited on.
    pub on: WaitOn,
    /// Whether input on the link ends the wait.
    pub input: bool,
    /// Whether room on the link ends the wait.
    pub room: bool,
    /// The row of the port the entry waits on, one past it (`Self::port`), and `0` for an entry
    /// that waits on no port: a wait that finds it ready names the port to ask for a connection,
    /// with no walk of the ports. Held in the room the two flags leave, so an entry is no larger.
    pub port: u8,
    /// The row of the face whose input the entry waits on, one past it (`Self::of_face`), and `0`
    /// for an entry of no face's input: a wait that finds it ready names the face to step, with no
    /// list of the faces kept beside the wait. Held in the same room as `port`, and wide enough
    /// for every row of a session's faces (`FACE_ROWS`).
    pub face: u16,
    /// Whether the entry's input is read by the session's own turn and by no face's step or port
    /// (`Self::for_turn`): a wait that finds it ready owes the session that turn, named so with
    /// no search of what the session waits on. Beside a face it is the answer of the dial under
    /// way in that face's row (`Self::for_dial`). Held in the room the flags leave, as `port` is.
    pub owes_turn: bool,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl LinkWait {
    /// A wait for the input of `on`.
    pub const fn input(on: WaitOn) -> Self {
        Self {
            on,
            input: true,
            room: false,
            port: 0,
            face: 0,
            owes_turn: false,
        }
    }

    /// A wait for the input of `on` that the session's own turn reads, a wait that finds it
    /// ready owing that turn (`Self::owes_turn`): a socket of the session's own, read by no face.
    pub const fn for_turn(on: WaitOn) -> Self {
        Self {
            owes_turn: true,
            ..Self::input(on)
        }
    }

    /// This wait as the one for the answer of the dial under way in the face row `row`
    /// ([`PendingDial::answer_wait`]): a wait that finds it ready owes the dial a look, and the
    /// face, which has no link yet, no step.
    #[must_use]
    pub fn for_dial(self, row: usize) -> Self {
        Self {
            owes_turn: true,
            ..self.of_face(row)
        }
    }

    /// Whether the entry waits for the answer of a dial under way ([`Self::for_dial`]).
    pub const fn answers_dial(&self) -> bool {
        self.owes_turn && self.face != 0
    }

    /// A wait for the input of `on` or for room on it.
    pub const fn input_or_room(on: WaitOn) -> Self {
        Self {
            on,
            input: true,
            room: true,
            port: 0,
            face: 0,
            owes_turn: false,
        }
    }

    /// A wait for room on `on` alone. A stack that cannot tell its input from its room ends the
    /// wait on either, which its waiter reads as a wait that ended early.
    pub const fn room(on: WaitOn) -> Self {
        Self {
            on,
            input: false,
            room: true,
            port: 0,
            face: 0,
            owes_turn: false,
        }
    }

    /// The wait of the port in row `row` on `on`, for its input, or for its input or room as
    /// `room` says. A row past what the entry holds names no port, which no session's rows reach
    /// (`PORT_ROWS`).
    pub const fn port(on: WaitOn, row: usize, room: bool) -> Self {
        Self {
            on,
            input: true,
            room,
            port: port_tag(row),
            face: 0,
            owes_turn: false,
        }
    }

    /// This entry, named as the input of the face in row `row`. A row past what the entry holds
    /// names no face (`FACE_ROWS`), which no session's faces reach.
    pub const fn of_face(self, row: usize) -> Self {
        Self {
            face: face_tag(row),
            ..self
        }
    }

    /// The row of the face the entry is named by, whose input it waits on (`Self::of_face`) or whose
    /// dial's answer (`Self::for_dial`), none for an entry of a port or a wake.
    pub fn face_row(&self) -> Option<usize> {
        self.face.checked_sub(1).map(usize::from)
    }

    /// The row of the port the entry waits on (`Self::port`), none for an entry of a link or a wake.
    pub fn port_row(&self) -> Option<usize> {
        self.port.checked_sub(1).map(usize::from)
    }
}

/// The most rows of ports an entry names (`LinkWait::port`): one fewer than its tag holds, the
/// tag's `0` naming no row.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub const PORT_ROWS: usize = u8::MAX as usize;

/// The most rows of faces an entry names (`LinkWait::of_face`), as `PORT_ROWS` is of ports. A
/// session whose faces fit names each face's row in its entry, so a wait's found entries are the
/// rows to step, as zenoh-pico's wait marks each peer it found ready on the peer itself.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub const FACE_ROWS: usize = u16::MAX as usize;

/// The tag of port row `row` in an entry, one past it, `0` past `PORT_ROWS`.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const fn port_tag(row: usize) -> u8 {
    if row < PORT_ROWS {
        (row as u8).saturating_add(1)
    } else {
        0
    }
}

/// The tag of face row `row` in an entry, one past it, `0` past `FACE_ROWS`.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const fn face_tag(row: usize) -> u16 {
    if row < FACE_ROWS {
        (row as u16).saturating_add(1)
    } else {
        0
    }
}

/// A wait that only looks again: bounded at a millisecond, the shortest wait a platform that
/// counts in milliseconds makes, so a look is no spin.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub const LOOK_US: u64 = 1_000;

/// Whether a link of this build may be left owing its stack the rest of what it was handed, so that a
/// wait of the session's may ask for its room ([`LinkWait::room`]): a stack that keeps something of its own
/// to tell of room keeps it only where this says so.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub const LINKS_OWE: bool = cfg!(wz_link_owes);

/// A wait's bound in microseconds ([`LinkWaits::wait`]) as the whole milliseconds a platform's
/// wait takes: rounded up, so the wait never ends short of the due it was read off and a bound
/// under a millisecond is no look of no time; past what a `u32` holds, its most.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[inline]
pub fn wait_ms(timeout_us: u64) -> u32 {
    // Rounded up by the sum: a quotient and its remainder are two divisions for one answer. Held to
    // the most first, so neither the sum nor the quotient is past its word.
    const MOST_US: u64 = u32::MAX as u64 * 1_000;
    (timeout_us.min(MOST_US).wrapping_add(999) / 1_000) as u32
}

/// The waits of one stack's links, made by a thread that does not drive them and with nothing of
/// the session held: one value for the stack, taken once when the session opens
/// ([`SessionLinks::waits`]), that waits on the handles its links name ([`WaitOn`]) and holds
/// nothing of any link.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait LinkWaits: Send + Sync {
    /// The wake this stack makes for a session ([`Self::wake`]), a value that owns what it is
    /// made of.
    type Wake: SessionWake + 'static;

    /// Block until one of `on` has input, or room for an entry that asks for it, or `timeout_us`
    /// microseconds have passed; at once when one already has, and when `on` is empty. The bound
    /// is on the session's clock, as every due it is read off is: the stack converts it once, to
    /// what its platform's wait takes ([`wait_ms`] for one in milliseconds). One of a look
    /// ([`LOOK_US`]) or less ends on the host's time even where the program moves the session's
    /// clock and leaves it standing: what a look is for is announced by nothing. A failed wait is a
    /// quiet link: the step that follows reads and reports the failure. An entry the stack cannot
    /// name to its platform bounds the wait at a look ([`LOOK_US`]), so it is not starved behind
    /// a wait on the others.
    fn wait(&self, on: &[LinkWait], timeout_us: u64);

    /// [`Self::wait`], moving the entries of `on` the wait found ready to its front, in any
    /// order: how many they are. A port is asked for a connection only once a wait found it ready,
    /// so a stack that cannot tell which were ready answers every entry, and each is looked at.
    ///
    /// A stack that holds its links' waits registered ([`Self::attach`]) answers this by taking
    /// what its registrations completed, in one call, and finds ready the entries of `on` they
    /// name; an entry it holds no registration for (another stack's handle) bounds that call at a
    /// look ([`LOOK_US`]), as [`Self::wait`] bounds one it cannot name.
    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        self.wait(on, timeout_us);
        on.len()
    }

    /// Register `on`, the input wait of a link just placed in its session, for as long as the link
    /// lives: what a stack whose waits are made by registration and not gathered each pass needs
    /// once a link (a Windows socket on the session's completion port, the key of its packets
    /// `on` itself; docs/size/win-budget/win-io-structure.md section 4.1). Called by the session's one
    /// reader, as the link is placed. Nothing undoes it: the registration ends with the link's
    /// handle, and a packet that names a handle closed meanwhile is a hint the step looks at
    /// again, as every wait's answer is ([`WaitOn`]). What the stack wrote into a link's buffer
    /// for it is ended by the link itself before the buffer goes
    /// (`StreamSocket::read_posted`, `DatagramSocket::recv_posted`). A stack that cannot register
    /// `on` leaves it to be waited on as `wait_ready` waits on an entry it holds none for. The
    /// provided form registers nothing, for a stack that gathers its waits.
    fn attach(&self, on: WaitOn) {
        let _ = on;
    }

    /// Keep now, for as long as these waits live, what each of `links` handles the session's
    /// waits may hold at once takes once they hold it ([`Self::attach`], a wait that names it):
    /// asked once, as the session opens and before its first link or listener is placed, with every
    /// handle its admission may hold at once (its links and its listeners). A stack that keeps
    /// something of its own for each handle it registers takes it from what this kept and nothing
    /// of the heap after; one that finds none left leaves the handle to be waited on as
    /// [`Self::attach`] leaves one it cannot register. The provided form keeps nothing, for a
    /// stack that registers nothing.
    fn hold_links(&self, links: usize) -> Result<(), LinksRefused> {
        let _ = links;
        Ok(())
    }

    /// Wait up to `timeout_us` microseconds for `on` to take more bytes: `true` once it will
    /// (or once it has failed or gone, which the send that follows reports), `false` when it
    /// still would not when the time is up.
    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool;

    /// Whether [`Self::wait_room`] on `on` waits for its room: `false` for a stack whose wait
    /// for room ends at once whatever the link takes, so a caller that waits until a link drains
    /// passes the time another way, rather than asking again at once with nothing moved. The
    /// provided form waits.
    fn waits_for_room(&self, on: WaitOn) -> bool {
        let _ = on;
        true
    }

    /// Whether a sleep that names the room of `on` among what it waits for lasts until that room
    /// comes, so its caller bounds it at its own due and not at a look: `false` for a stack whose wait
    /// ends before it whatever the link takes, and where the sleep would take from another wait what
    /// that one is woken by. `apart` says it takes nothing of the session's reader: it names this
    /// stack's bell ([`Self::bell`]), or no other thread waits. The provided form is that of a stack
    /// whose every wait for room does ([`Self::waits_for_room`]).
    fn parks_for_room(&self, on: WaitOn, apart: bool) -> bool {
        let _ = apart;
        self.waits_for_room(on)
    }

    /// A wake of this stack's, made once for a session at its open: a handle a wait over the
    /// session's links names beside them ([`WaitOn::Wake`]), and the waker any thread makes it
    /// ready with. `None` for a stack that has none, whose waits a wake beside them bounds at a
    /// look instead; one the stack makes and did not is refused ([`WakeRefused`]) and never `None`.
    /// The provided form has none.
    fn wake(&self) -> Result<Option<Self::Wake>, WakeRefused> {
        Ok(None)
    }

    /// A second wake of this stack's, made once for a session at its open beside [`Self::wake`]: the
    /// one the sends that wait for their links' room at once share, which the session's reader names in
    /// none of its waits, as a wait that names a wake takes it from the others. `None` for a stack
    /// that has none, whose waiting sends look again after a look ([`LOOK_US`]); refused as
    /// [`Self::wake`] is. The provided form has none.
    fn bell(&self) -> Result<Option<Self::Wake>, WakeRefused> {
        Ok(None)
    }

    /// Of a stack that rings [`Self::bell`] itself, for the sends that sleep in its waits, whether one
    /// of those the last ring was for is still to wake: the bell is that one's until it did, and a send
    /// that waited beside it takes it from no wait of its own. `None`, the provided form's, where the
    /// session alone rings it.
    fn bell_owed(&self) -> Option<bool> {
        None
    }

    /// Wait for `wake`, one of this stack's own ([`Self::wake`]), for at most `within_us`
    /// microseconds of the host's time whatever the session's clock reads, so a wait whose program
    /// leaves that clock standing ends still: `false` once that time ran out, `true` where the wait
    /// ended sooner, the wake woken or not, which its caller looks at. What a program's clock is moved
    /// for wakes the wake. The provided form is that of a stack whose waits count the host's time
    /// ([`Self::wait_ready`]).
    fn wait_wake(&self, wake: WaitOn, within_us: u64) -> bool {
        self.wait_ready(&mut [LinkWait::input(wake)], within_us) != 0
    }

    /// Have every wake of this stack's links wake `waker` as well, from now on, once until the
    /// wait beside them ends ([`Self::beside_waited`]): how a wait made by another stack beside
    /// these links ends for their input and room as for its own
    /// (`crate::either_links::JoinedWaits`). `true` once it does; `false` for a stack that
    /// cannot, the provided form's, whose links a wait beside them looks at between bounded waits.
    fn wake_beside(&self, waker: &core::task::Waker) -> bool {
        let _ = waker;
        false
    }

    /// A wait over the stack whose waker [`Self::wake_beside`] named ended, after it drained that
    /// wake where it found it written: the next wake of these links wakes it again. Until then a
    /// wake of these wakes it no more, since what it is for is looked at after that wait ends. The
    /// provided form does nothing, as a stack that names no waker beside its links.
    fn beside_waited(&self) {}

    /// The close of the session these waits are of began: each bounded wait made from now on ends on
    /// the host's time as well as on the session's clock. The program may move that clock itself and
    /// move it no more until the close it called returns, which would leave a wait past a look
    /// ([`LOOK_US`]) to what it names alone. Called by the close ahead of its first wait. The provided
    /// form does nothing, as a stack whose waits the host's time ends.
    fn close_began(&self) {}

    /// Whether an entry of `on` that names a link of this stack's already has what it waits for,
    /// without waiting; each asked that has not keeps this stack's wake, so what comes for it later
    /// wakes it (and whatever [`Self::wake_beside`] named). An entry of another stack's is not
    /// asked. The provided form answers `true`: a stack that cannot tell is looked at again.
    fn any_ready(&self, on: &[LinkWait]) -> bool {
        let _ = on;
        true
    }

    /// Whether this stack ever marks what an entry holds ([`Self::mark_of`]): a session over one
    /// that never does leaves the asking out of its build. The provided form never does.
    const TELLS: bool = false;

    /// The bits of [`Self::marks`] that say `on`, a link, a port or an opening of this stack's,
    /// holds something to read, for as long as `on` stands; `None` for an entry this stack marks in
    /// no word, whose input a wait alone finds, the provided form's answer.
    fn mark_of(&self, on: WaitOn) -> Option<u32> {
        let _ = on;
        None
    }

    /// What every link of this stack's holds, one word read once, with no lock, no call of the
    /// system's and no wake kept: a link whose bits ([`Self::mark_of`]) are clear holds nothing. What
    /// came to a link stays marked until a read left it with nothing, so a session that looks at every
    /// step misses nothing that comes between two looks. A bit may be shared, so one that is set has
    /// its link asked. The provided form marks none.
    fn marks(&self) -> u32 {
        0
    }

    /// Whether the calling thread is inside a call this stack makes into the program for the session
    /// whose links' calls `calls_at` counts, asked once that count holds one: whoever made the call
    /// holds what it is made under, the session's lock, a face's place or the link's own transmit
    /// half. A stack that cannot tell the thread of such a call answers `false`. The provided form
    /// calls no program.
    #[cfg(feature = "app-link")]
    fn calls_program_for(&self, calls_at: wz_session_core::app_link_table::CallsAt) -> bool {
        let _ = calls_at;
        false
    }

    /// Run `write`, which writes the session's word beside the calls counted in it
    /// ([`SessionLinks::lend_word`]), with none counted meanwhile, shown it. A stack that counts them
    /// shows a hold of the table it counts them in; the provided form is of one that counts none.
    #[cfg(feature = "app-link")]
    fn between_calls(
        &self,
        write: &mut dyn FnMut(&wz_session_core::app_link_table::CallsStill<'_>),
    ) {
        write(&wz_session_core::app_link_table::CallsStill::none_counted());
    }

    /// The datagrams the session's links lost since this was last asked, each made on a thread the
    /// program may not be called on for its link, which does not keep it: counted anew from here.
    /// The provided form calls no program.
    fn take_sends_not_made(&self) -> u32 {
        0
    }

    /// A readiness set of this stack's, made for one thread that owns some of a session's links
    /// and waits on them alone ([`ReadySet`]): each link registered once, for as long as the
    /// thread owns it, rather than gathered into a wait at every pass. `None` for a stack that
    /// has none, whose links the session's reader keeps waiting on as it gathers its waits; the
    /// provided form has none. Refused where the heap had no room for one the stack would have made.
    fn ready_set(&self) -> Result<Option<AnySet>, HeapRefused> {
        Ok(None)
    }

    /// Whether [`Self::ready_set`] makes a set, told without making one: what decides, at a start
    /// of a session's read task, whether its links go to threads that own them. The provided form
    /// makes one to tell.
    fn makes_ready_sets(&self) -> bool {
        matches!(self.ready_set(), Ok(Some(_)))
    }
}

/// A readiness set: the links one thread owns, each held once under a key of the owner's
/// (`LinkWaits::ready_set`), and a wake of the set's own, waited on together by one wait that
/// answers the keys of the links found ready. A link is held and let go of, and the set woken,
/// from any thread; the wait is made by the set's owner alone. A link's readiness is level: one
/// whose input stays unread is found ready again by the next wait. What a wait answers is a hint,
/// as every wait's is: the step that follows reads the link.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait ReadySet: Send + Sync {
    /// Hold `on` under `key`, waited on for its input and, where `room`, for room as well; a
    /// link held already keeps its key and has what it is waited on for changed. A wait under way
    /// sees the change by its end at the latest. `false` where the stack refused, the link then
    /// not held.
    fn hold(&self, on: WaitOn, key: usize, room: bool) -> bool;

    /// Let go of `on`, held before; nothing for a link not held.
    fn let_go(&self, on: WaitOn);

    /// End the wait under way, or the next one where none is.
    fn wake(&self);

    /// Wait up to `timeout_ms` for a link held to be ready, or for the wake: the keys of the
    /// links found ready written to the front of `keys`, how many, at most its length. A wake
    /// found is taken and answers no key; a wait that failed answers none, and the owner's step
    /// reads each of its links as after a bound.
    fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize;

    /// Look for a link ready, or the wake, for up to `budget_ns` nanoseconds without the calling
    /// thread ever sleeping, so what comes inside the budget finds it on a processor that did not
    /// go idle; the thread gives way to the others of its processor between looks. The keys found
    /// as [`Self::wait`] answers them, `Some(0)` for the wake alone; `None` where the budget
    /// passed with neither. The provided form looks for nothing.
    fn wait_awake(&self, keys: &mut [usize], budget_ns: u64) -> Option<usize> {
        let _ = (keys, budget_ns);
        None
    }

    /// The set itself as a handle the host's readiness waits on, by the stack's number for it
    /// (an `epoll` or a `kqueue` descriptor): ready while a link it holds is ready or its wake
    /// was made, so a driver of an executor waits on it in the owner's place and the owner's next
    /// [`Self::wait`], bounded at nothing, takes what it found. `None` for a set no readiness of
    /// the host names, whose owner is looked at again after a millisecond; the provided form has
    /// none.
    fn handle(&self) -> Option<usize> {
        None
    }
}

/// A readiness set of any type, owned: what a `Box<dyn ReadySet>` is but for its table of
/// functions, which a library loaded at any address writes as it is loaded.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct AnySet {
    /// The set, a block of its own ([`Self::try_new`]).
    at: NonNull<()>,
    /// [`Self::answer`] of the set's type.
    answer: unsafe fn(NonNull<()>, SetAsk<'_>) -> Option<usize>,
}

/// What an [`AnySet`] asks of its set, each the [`ReadySet`] call of its name.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
enum SetAsk<'a> {
    Hold {
        on: WaitOn,
        key: usize,
        room: bool,
    },
    LetGo(WaitOn),
    Wake,
    Wait {
        keys: &'a mut [usize],
        timeout_ms: u32,
    },
    WaitAwake {
        keys: &'a mut [usize],
        budget_ns: u64,
    },
    Handle,
    /// Drop the set and give its block back.
    End,
}

// SAFETY: the set is `Send` and `Sync` (`ReadySet`'s bounds), owned by this value alone and reached
// through shared references but for its end, which has it alone.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe impl Send for AnySet {}
// SAFETY: as for `Send` above.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe impl Sync for AnySet {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl AnySet {
    /// `set`, in a block of its own, dropped where the heap refuses it.
    pub fn try_new<S: ReadySet + 'static>(set: S) -> Result<Self, HeapRefused> {
        let set = crate::kept::try_box(set).map_err(|_| HeapRefused)?;
        Ok(Self {
            at: crate::kept::Block::into_raw(set).cast::<()>(),
            answer: Self::answer::<S>,
        })
    }

    /// The set at `at` asked `ask`: `Some` for a link held, for a wait's count and for a handle.
    ///
    /// # Safety
    /// `at` is the block of an `S` that [`Self::try_new`] made, not given back, and nothing reaches it
    /// during or after a [`SetAsk::End`].
    unsafe fn answer<S: ReadySet>(at: NonNull<()>, ask: SetAsk<'_>) -> Option<usize> {
        let at = at.cast::<S>();
        if let SetAsk::End = ask {
            // SAFETY: the caller's contract: the block is given back once, reached by nothing else.
            drop(unsafe { crate::kept::Block::from_raw(at) });
            return None;
        }
        // SAFETY: the caller's contract: the set stands, reached by shared references alone.
        let set = unsafe { at.as_ref() };
        match ask {
            SetAsk::Hold { on, key, room } => set.hold(on, key, room).then_some(0),
            SetAsk::LetGo(on) => {
                set.let_go(on);
                None
            }
            SetAsk::Wake => {
                set.wake();
                None
            }
            SetAsk::Wait { keys, timeout_ms } => Some(set.wait(keys, timeout_ms)),
            SetAsk::WaitAwake { keys, budget_ns } => set.wait_awake(keys, budget_ns),
            SetAsk::Handle => set.handle(),
            SetAsk::End => None,
        }
    }

    fn ask(&self, ask: SetAsk<'_>) -> Option<usize> {
        // SAFETY: `answer` is of the type `at` was made of (`Self::try_new` sets both and nothing else
        // sets either), and the block stands until this value's drop, the one asker of an end.
        unsafe { (self.answer)(self.at, ask) }
    }

    /// [`ReadySet::hold`].
    pub fn hold(&self, on: WaitOn, key: usize, room: bool) -> bool {
        self.ask(SetAsk::Hold { on, key, room }).is_some()
    }

    /// [`ReadySet::let_go`].
    pub fn let_go(&self, on: WaitOn) {
        self.ask(SetAsk::LetGo(on));
    }

    /// [`ReadySet::wake`].
    pub fn wake(&self) {
        self.ask(SetAsk::Wake);
    }

    /// [`ReadySet::wait`].
    pub fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
        self.ask(SetAsk::Wait { keys, timeout_ms }).unwrap_or(0)
    }

    /// [`ReadySet::wait_awake`].
    pub fn wait_awake(&self, keys: &mut [usize], budget_ns: u64) -> Option<usize> {
        self.ask(SetAsk::WaitAwake { keys, budget_ns })
    }

    /// [`ReadySet::handle`].
    pub fn handle(&self) -> Option<usize> {
        self.ask(SetAsk::Handle)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl Drop for AnySet {
    fn drop(&mut self) {
        self.ask(SetAsk::End);
    }
}

/// Why a stack that makes the wakes of a session ([`LinkWaits::wake`], [`LinkWaits::bell`]) made none:
/// a session opened without one would look for its room and its calls by the clock for its whole life,
/// so its open is refused.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeRefused {
    /// The heap had no room for it.
    Heap,
    /// The system made none of what the wake is made of: on a POSIX host, a descriptor.
    #[cfg(unix)]
    NoWait {
        /// The system's code.
        code: u32,
    },
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl From<HeapRefused> for WakeRefused {
    fn from(_: HeapRefused) -> Self {
        Self::Heap
    }
}

/// Why a stack's waits could not keep what the handles of a session's links take
/// ([`LinkWaits::hold_links`]). Nothing was kept.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinksRefused {
    /// The memory had none to give.
    NoMemory {
        /// The bytes asked for.
        bytes: usize,
    },
    /// The system made none of what the stack's waits are made of: on Windows, the session's
    /// completion port, or the timer of high resolution its waits end at, which Windows 10 1803
    /// and later make.
    #[cfg(windows)]
    NoWait {
        /// The system's code.
        code: u32,
    },
}

/// The waits of a stack whose links name nothing to wait on: each of them waits in its own loop,
/// so no wait is asked of this. One asked anyway ends at once, and a wait for room finds it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, Default)]
pub struct NoWaits;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl LinkWaits for NoWaits {
    type Wake = StackWake;

    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        let _ = (on, timeout_us);
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        let _ = (on, timeout_us);
        true
    }

    fn waits_for_room(&self, on: WaitOn) -> bool {
        let _ = on;
        false
    }
}

/// A shared link is a link: the same object is usually the session's
/// `Rc<dyn BoxedLinkDriver>` sink too, so the loop takes a clone of that `Rc`.
///
/// Absent under `session-slot`, where nothing is shared by a pointer: the driver
/// is a value in the session's slot and the pump reads it through a handle to that
/// slot (fixed-memory step S9c).
#[cfg(not(feature = "session-slot"))]
impl<T: SessionDatagramLink + ?Sized> SessionDatagramLink for Rc<T> {
    fn service(&self) {
        (**self).service()
    }

    fn service_within(&self, max_wait_us: u64) {
        (**self).service_within(max_wait_us)
    }

    fn uses_wake_budget(&self) -> bool {
        (**self).uses_wake_budget()
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        (**self).next_unit()
    }

    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        (**self).unit_over(unit, after)
    }

    #[inline(always)]
    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        (**self).unit_after(unit, by)
    }

    fn lost(&self) -> Option<LostCause> {
        (**self).lost()
    }

    fn part_came(&self) -> bool {
        (**self).part_came()
    }

    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        (**self).held_part()
    }

    fn holds_input(&self) -> bool {
        (**self).holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        (**self).waits_for_buffer()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        (**self).may_hold_unread()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        (**self).behind_another()
    }

    #[cfg(wz_link_owes)]
    fn owes_write(&self) -> bool {
        (**self).owes_write()
    }

    #[cfg(wz_link_owes)]
    fn owes_write_if_free(&self) -> Option<bool> {
        (**self).owes_write_if_free()
    }

    #[cfg(wz_link_owes)]
    fn took_owed(&self) -> bool {
        (**self).took_owed()
    }

    #[cfg(wz_link_owes)]
    fn peer_counts(&self) -> Option<PeerCounts> {
        (**self).peer_counts()
    }

    #[cfg(wz_link_owes)]
    fn silent_for(&self, silent_us: u64) {
        (**self).silent_for(silent_us);
    }

    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        (**self).write_owed_now()
    }

    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        (**self).read_ahead(by)
    }

    #[cfg(wz_link_owes)]
    fn take_back(&self, store: &dyn InputStore) -> bool {
        (**self).take_back(store)
    }

    #[cfg(all(wz_requests_stay, wz_link_owes))]
    fn serve_for_room(&self) -> bool {
        (**self).serve_for_room()
    }

    fn loses_untold(&self) -> bool {
        (**self).loses_untold()
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        (**self).close_turn(now_us)
    }

    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        (**self).read_out_turn(now_us)
    }

    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        (**self).asking_turn(asks, now_us)
    }

    fn wait_to_read_out(&self) {
        (**self).wait_to_read_out();
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        (**self).lean_framing()
    }

    #[cfg(feature = "udp-listen")]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        (**self).wake_on_input(waker);
    }

    #[cfg(feature = "alloc")]
    fn input_wait(&self) -> Option<WaitOn> {
        (**self).input_wait()
    }

    #[cfg(feature = "alloc")]
    fn room_wait(&self) -> Option<WaitOn> {
        (**self).room_wait()
    }

    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        (**self).step_due_ms()
    }

    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        (**self).keeps_timer()
    }

    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        (**self).sealed()
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        (**self).expiry_left_ms()
    }
}

/// A link in a cell is a link: the handle the drive loop pumps names the same driver the
/// session's actions send through (`crate::link_cells`).
#[cfg(not(feature = "session-slot"))]
impl<T: SessionDatagramLink + ?Sized, N: crate::link_cells::CountKind> SessionDatagramLink
    for crate::link_cells::CellRc<T, N>
{
    fn service(&self) {
        (**self).service()
    }

    fn service_within(&self, max_wait_us: u64) {
        (**self).service_within(max_wait_us)
    }

    fn uses_wake_budget(&self) -> bool {
        (**self).uses_wake_budget()
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        (**self).next_unit()
    }

    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        (**self).unit_over(unit, after)
    }

    #[inline(always)]
    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        (**self).unit_after(unit, by)
    }

    fn lost(&self) -> Option<LostCause> {
        (**self).lost()
    }

    fn part_came(&self) -> bool {
        (**self).part_came()
    }

    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        (**self).held_part()
    }

    fn holds_input(&self) -> bool {
        (**self).holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        (**self).waits_for_buffer()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        (**self).may_hold_unread()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        (**self).behind_another()
    }

    #[cfg(wz_link_owes)]
    fn owes_write(&self) -> bool {
        (**self).owes_write()
    }

    #[cfg(wz_link_owes)]
    fn owes_write_if_free(&self) -> Option<bool> {
        (**self).owes_write_if_free()
    }

    #[cfg(wz_link_owes)]
    fn took_owed(&self) -> bool {
        (**self).took_owed()
    }

    #[cfg(wz_link_owes)]
    fn peer_counts(&self) -> Option<PeerCounts> {
        (**self).peer_counts()
    }

    #[cfg(wz_link_owes)]
    fn silent_for(&self, silent_us: u64) {
        (**self).silent_for(silent_us);
    }

    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        (**self).write_owed_now()
    }

    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        (**self).read_ahead(by)
    }

    #[cfg(wz_link_owes)]
    fn take_back(&self, store: &dyn InputStore) -> bool {
        (**self).take_back(store)
    }

    #[cfg(all(wz_requests_stay, wz_link_owes))]
    fn serve_for_room(&self) -> bool {
        (**self).serve_for_room()
    }

    fn loses_untold(&self) -> bool {
        (**self).loses_untold()
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        (**self).close_turn(now_us)
    }

    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        (**self).read_out_turn(now_us)
    }

    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        (**self).asking_turn(asks, now_us)
    }

    fn wait_to_read_out(&self) {
        (**self).wait_to_read_out();
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        (**self).lean_framing()
    }

    #[cfg(feature = "udp-listen")]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        (**self).wake_on_input(waker);
    }

    #[cfg(feature = "alloc")]
    fn input_wait(&self) -> Option<WaitOn> {
        (**self).input_wait()
    }

    #[cfg(feature = "alloc")]
    fn room_wait(&self) -> Option<WaitOn> {
        (**self).room_wait()
    }

    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        (**self).step_due_ms()
    }

    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        (**self).keeps_timer()
    }

    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        (**self).sealed()
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        (**self).expiry_left_ms()
    }
}

/// A reference that counts nothing on a link its owner holds is a link, read while the owner
/// lives (`crate::link_cells::CellOwner`).
#[cfg(not(feature = "session-slot"))]
impl<T: SessionDatagramLink + ?Sized, N: crate::link_cells::CountKind> SessionDatagramLink
    for crate::link_cells::CellRef<T, N>
{
    fn service(&self) {
        (**self).service()
    }

    fn service_within(&self, max_wait_us: u64) {
        (**self).service_within(max_wait_us)
    }

    fn uses_wake_budget(&self) -> bool {
        (**self).uses_wake_budget()
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        (**self).next_unit()
    }

    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        (**self).unit_over(unit, after)
    }

    #[inline(always)]
    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        (**self).unit_after(unit, by)
    }

    fn lost(&self) -> Option<LostCause> {
        (**self).lost()
    }

    fn part_came(&self) -> bool {
        (**self).part_came()
    }

    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        (**self).held_part()
    }

    fn holds_input(&self) -> bool {
        (**self).holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        (**self).waits_for_buffer()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        (**self).may_hold_unread()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        (**self).behind_another()
    }

    #[cfg(wz_link_owes)]
    fn owes_write(&self) -> bool {
        (**self).owes_write()
    }

    #[cfg(wz_link_owes)]
    fn owes_write_if_free(&self) -> Option<bool> {
        (**self).owes_write_if_free()
    }

    #[cfg(wz_link_owes)]
    fn took_owed(&self) -> bool {
        (**self).took_owed()
    }

    #[cfg(wz_link_owes)]
    fn peer_counts(&self) -> Option<PeerCounts> {
        (**self).peer_counts()
    }

    #[cfg(wz_link_owes)]
    fn silent_for(&self, silent_us: u64) {
        (**self).silent_for(silent_us);
    }

    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        (**self).write_owed_now()
    }

    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        (**self).read_ahead(by)
    }

    #[cfg(wz_link_owes)]
    fn take_back(&self, store: &dyn InputStore) -> bool {
        (**self).take_back(store)
    }

    #[cfg(all(wz_requests_stay, wz_link_owes))]
    fn serve_for_room(&self) -> bool {
        (**self).serve_for_room()
    }

    fn loses_untold(&self) -> bool {
        (**self).loses_untold()
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        (**self).close_turn(now_us)
    }

    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        (**self).read_out_turn(now_us)
    }

    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        (**self).asking_turn(asks, now_us)
    }

    fn wait_to_read_out(&self) {
        (**self).wait_to_read_out();
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        (**self).lean_framing()
    }

    #[cfg(feature = "udp-listen")]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        (**self).wake_on_input(waker);
    }

    #[cfg(feature = "alloc")]
    fn input_wait(&self) -> Option<WaitOn> {
        (**self).input_wait()
    }

    #[cfg(feature = "alloc")]
    fn room_wait(&self) -> Option<WaitOn> {
        (**self).room_wait()
    }

    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        (**self).step_due_ms()
    }

    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        (**self).keeps_timer()
    }

    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        (**self).sealed()
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_left_ms(&self) -> Option<u64> {
        (**self).expiry_left_ms()
    }
}

/// The protocol of a link, as a locator's scheme names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkProto {
    /// `udp/`: datagrams.
    Udp,
    /// `tcp/`: a byte stream.
    Tcp,
    /// `tls/`: a byte stream inside a TLS 1.3 channel, each end proving its key
    /// (decision D9 of `docs/session-lifecycle-intent.md`).
    Tls,
}

impl LinkProto {
    /// The locator scheme that names the protocol: `udp`, `tcp` or `tls`, the kind's
    /// ([`wz_session_core::link::LinkKind::scheme`]).
    pub const fn scheme(self) -> &'static str {
        self.kind().scheme()
    }

    /// The kind of link a link of the protocol is, which names the scheme of its locators and
    /// what it reports of itself.
    pub const fn kind(self) -> wz_session_core::link::LinkKind {
        use wz_session_core::link::LinkKind;
        match self {
            LinkProto::Udp => LinkKind::Udp,
            LinkProto::Tcp => LinkKind::Tcp,
            LinkProto::Tls => LinkKind::Tls,
        }
    }

    /// What a link of the protocol reports of itself to a connectivity plane
    /// (`BoxedLinkDriver::link_subject`): its kind, which says whether it is streamed and how
    /// reliable. The NICs its address sits on are not resolved, so they read as undetermined and
    /// not as none: an answer a link that does not ask the platform cannot give.
    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    pub fn subject(self) -> &'static wz_session_core::link::LinkSubject {
        use wz_session_core::link::{LinkKind, LinkSubject};
        static UDP: LinkSubject = LinkSubject {
            kind: Some(LinkKind::Udp),
            ..LinkSubject::UNKNOWN
        };
        static TCP: LinkSubject = LinkSubject {
            kind: Some(LinkKind::Tcp),
            ..LinkSubject::UNKNOWN
        };
        static TLS: LinkSubject = LinkSubject {
            kind: Some(LinkKind::Tls),
            ..LinkSubject::UNKNOWN
        };
        match self {
            LinkProto::Udp => &UDP,
            LinkProto::Tcp => &TCP,
            LinkProto::Tls => &TLS,
        }
    }
}

/// What a dial names and a listener is bound to: the kind of link and the end it reaches, each kind
/// in the form its own locators take. Every link of this runtime is reached by one of these, so a
/// stack is asked for any link by one type and answers for the kinds it carries; a kind it does not
/// carry is [`LinkOpenError::Unsupported`]. The text of a locator is read in one place
/// (`crate::locator_text`) and written in one ([`Locator::text`]).
// A path's text is held in place up to MAX_LOCATOR_LEN, with a heap or without one, so the
// variants that name a path are as large as the bound; a value of this type is a step's, on the
// stack, never a table's row, and boxing the large ones would take the heap a fixed build has not.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locator {
    /// A link over IP: `udp/`, `tcp/` or `tls/` to an address and a port.
    Ip(IpLocator),
    /// A link over a serial line: `serial/` to a device or a pin pair, at a baud rate.
    #[cfg(feature = "serial")]
    Serial(SerialLocator),
    /// A WebSocket link: `ws/` to an address and a port, over a TCP connection.
    #[cfg(feature = "ws")]
    Ws(WsLocator),
    /// A link over a pair of named FIFOs on this host: `unixpipe/` to a base path.
    #[cfg(feature = "unixpipe")]
    Unixpipe(UnixpipeLocator),
    /// A link over a Unix-domain stream socket on this host: `unixsock-stream/` to its path.
    #[cfg(feature = "unixsock-stream")]
    UnixsockStream(UnixsockLocator),
    /// A link over a vsock socket: `vsock/` to a context and a port.
    #[cfg(feature = "vsock")]
    Vsock(VsockLocator),
    /// A QUIC connection: `quic/` to an address and a port, with the streams it offers.
    #[cfg(feature = "quic")]
    Quic(QuicLocator),
    /// A DTLS session over UDP: `dtls/` to an address and a port.
    #[cfg(feature = "dtls")]
    Dtls(DtlsLocator),
}

/// The kind of link a [`Locator`] names, with none of the end it reaches: what a reader that answers
/// by the kind alone reads (the facilities an open asks of the system), in every build, whichever
/// kinds the build carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocatorKind {
    /// A link over IP that speaks this protocol.
    Ip(LinkProto),
    /// A serial line.
    Serial,
    /// A WebSocket over a TCP connection.
    Ws,
    /// A pair of named FIFOs on this host.
    Unixpipe,
    /// A Unix-domain stream socket on this host.
    UnixsockStream,
    /// A vsock socket, between a virtual machine and its host or another machine of the host.
    Vsock,
    /// A QUIC connection over UDP.
    Quic,
    /// A DTLS session over UDP.
    Dtls,
}

/// The locator of a link over IP: a protocol and the end it reaches, an IPv4 or an IPv6 address
/// and a port: `udp/a.b.c.d:port`, `tcp/[x:y::z]:port`, `tls/...`. The address is `core::net`'s,
/// which every stack's socket seam takes, so one locator reaches datagram and stream links alike
/// and a stack refuses a family it does not carry when it opens the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpLocator {
    /// The protocol the link speaks.
    pub proto: LinkProto,
    /// The end the link reaches.
    pub at: SocketAddr,
}

impl IpLocator {
    /// zenoh's text of the locator, written without `core::fmt` into text of
    /// [`LONGEST_IP_LOCATOR_LEN`] bytes, so every IP locator is written whole. Whether the build's
    /// pair of locators holds it, under a bound that pair states, is the admission's question
    /// ([`crate::udp_link::ends_fit`]): every IPv4 locator does, the bound being held at compile
    /// time to at least [`LONGEST_IPV4_LOCATOR_LEN`].
    pub fn text(&self) -> FixedText<LONGEST_IP_LOCATOR_LEN> {
        let mut text = FixedText::new();
        self.write(&mut text);
        text
    }

    /// Write zenoh's text of the locator into `out`.
    fn write<W: TextOut>(&self, out: &mut W) {
        wz_session_core::link::LinkEnds::ip(self.proto.kind(), self.at, self.at).write_src(out);
    }
}

/// The locator of a WebSocket link, as zenoh's WebSocket link reads one: `ws/<address>:<port>`,
/// the socket address a TCP connection is made to and the RFC 6455 upgrade runs over
/// (`io/zenoh-links/zenoh-link-ws/src/lib.rs` @ `pub async fn get_ws_addr(`). Upstream's link
/// reads no config key and no metadata of its own, so a locator holds the end alone.
#[cfg(feature = "ws")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WsLocator {
    /// The end the link reaches.
    pub at: SocketAddr,
}

#[cfg(feature = "ws")]
impl WsLocator {
    /// Write zenoh's text of the locator into `out`: the IP form under the `ws` scheme.
    fn write<W: TextOut>(&self, out: &mut W) {
        wz_session_core::link::LinkEnds::ip(wz_session_core::link::LinkKind::Ws, self.at, self.at)
            .write_src(out);
    }
}

/// The locator of a DTLS link: `dtls/<address>:<port>`, the socket address its datagrams are sent
/// to, under its own scheme. The keys a session of it proves are its endpoint's, no part of the
/// locator, so a locator holds the end alone.
#[cfg(feature = "dtls")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DtlsLocator {
    /// The end the link reaches.
    pub at: SocketAddr,
}

#[cfg(feature = "dtls")]
impl DtlsLocator {
    /// Write the text of the locator into `out`: the IP form under the `dtls` scheme.
    fn write<W: TextOut>(&self, out: &mut W) {
        wz_session_core::link::LinkEnds::ip(
            wz_session_core::link::LinkKind::Dtls,
            self.at,
            self.at,
        )
        .write_src(out);
    }
}

/// The locator of a link over a serial line, as zenoh's serial link and zenoh-pico's read one:
/// `serial/<line>[#baudrate=<n>[;exclusive=<b>][;tout=<us>][;release_on_close=<b>]]`, the line
/// a device path or a `<tx>.<rx>` pin pair
/// (`io/zenoh-links/zenoh-link-serial/src/lib.rs` @ `pub const PORT_EXCLUSIVE_RAW: &str = "exclusive";`,
/// `vendor/zenoh-pico/src/link/transport/upper/serial_protocol.c` @ `_z_serial_endpoint_parse`).
/// The grammar is the session core's (`wz_session_core::locator_grammar`), read and written there
/// for this engine and the heap profile's leaf alike.
#[cfg(feature = "serial")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialLocator {
    /// The line the link runs over.
    pub line: SerialLine,
    /// The baud rate, as written; whether the line can run at it is the device's to answer when
    /// it opens the line.
    pub baudrate: u32,
    /// The three keys of upstream's serial link beyond the baud rate.
    pub options: SerialOptions,
}

/// The line a serial link runs over: a device a host opens by its path, or a UART an MCU names
/// by its transmit and receive pins. The path has one slot, empty for a pin pair, and the line is
/// read as the grammar names it ([`Self::address`]): a variant holding the path beside one
/// holding two pins would make the pins as large as the path and set the kinds' sizes apart.
#[cfg(feature = "serial")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialLine {
    /// The device's path; empty for a pin pair.
    device: SerialPath,
    /// The transmit and receive pins of a pin pair; zero for a device.
    pins: (u32, u32),
}

#[cfg(feature = "serial")]
impl SerialLine {
    /// The device at `path`.
    pub const fn device(path: SerialPath) -> Self {
        Self {
            device: path,
            pins: (0, 0),
        }
    }

    /// The UART on the transmit pin `tx` and the receive pin `rx`.
    pub const fn pins(tx: u32, rx: u32) -> Self {
        Self {
            device: SerialPath::EMPTY,
            pins: (tx, rx),
        }
    }

    /// The line as the grammar names it: the device's path, or the pin pair.
    pub fn address(&self) -> SerialAddress<'_> {
        if self.device.is_empty() {
            let (tx, rx) = self.pins;
            SerialAddress::Pins { tx, rx }
        } else {
            SerialAddress::Device(self.device.as_str())
        }
    }
}

/// A path held inline so a [`Locator`] stays `Copy`: at most `N` bytes, the most a locator of
/// its kind in a row of the build ([`MAX_LOCATOR_LEN`](caps::MAX_LOCATOR_LEN)) can name, so a link
/// over any path it holds can be named in its faces' rows (`SerialPath`, `UnixpipePath`,
/// `UnixsockPath`).
#[cfg(any(feature = "serial", feature = "unixpipe", feature = "unixsock-stream"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LinkPath<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

/// The path of a serial device: what a row leaves after `serial/`.
#[cfg(feature = "serial")]
pub type SerialPath = LinkPath<SERIAL_PATH_LEN>;

/// The longest device path a [`SerialPath`] holds: what a row of
/// [`MAX_LOCATOR_LEN`](caps::MAX_LOCATOR_LEN) bytes leaves after `serial/`.
#[cfg(feature = "serial")]
pub const SERIAL_PATH_LEN: usize =
    wz_session_core::locator_directory::LOCATOR_TEXT_BYTES.saturating_sub(SERIAL_SCHEME.len() + 1);

/// The base path of a unixpipe link's FIFOs.
#[cfg(feature = "unixpipe")]
pub type UnixpipePath = LinkPath<UNIXPIPE_PATH_LEN>;

/// The longest base path a [`UnixpipePath`] holds: what a row of
/// [`MAX_LOCATOR_LEN`](caps::MAX_LOCATOR_LEN) bytes leaves after `unixpipe/` and the longest
/// suffix a link appends to name the FIFO of one of its ends, `_downlink` and a `u32` in decimal
/// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `let suffix_str = suffix.to_string();`),
/// so both ends of every link over the path are named in its faces' rows.
#[cfg(feature = "unixpipe")]
pub const UNIXPIPE_PATH_LEN: usize = wz_session_core::locator_directory::LOCATOR_TEXT_BYTES
    .saturating_sub(UNIXPIPE_SCHEME.len() + 1 + UNIXPIPE_LONGEST_SUFFIX.len());

/// The longest suffix a unixpipe link appends to its base path.
#[cfg(feature = "unixpipe")]
const UNIXPIPE_LONGEST_SUFFIX: &str = "_downlink4294967295";

/// The scheme of a link over a Unix-domain stream socket, as zenoh names it
/// (`io/zenoh-links/zenoh-link-unixsock_stream/src/lib.rs` @
/// `pub const UNIXSOCKSTREAM_LOCATOR_PREFIX: &str = "unixsock-stream";`).
#[cfg(feature = "unixsock-stream")]
pub const UNIXSOCK_STREAM_SCHEME: &str = wz_session_core::endpoint::Scheme::UnixsockStream.as_str();

/// The path of a Unix-domain stream socket.
#[cfg(feature = "unixsock-stream")]
pub type UnixsockPath = LinkPath<UNIXSOCK_PATH_LEN>;

/// The longest socket path a [`UnixsockPath`] holds: what a row of
/// [`MAX_LOCATOR_LEN`](caps::MAX_LOCATOR_LEN) bytes leaves after `unixsock-stream/`, so the
/// listening end of every link over the path is named in its faces' rows.
#[cfg(feature = "unixsock-stream")]
pub const UNIXSOCK_PATH_LEN: usize = wz_session_core::locator_directory::LOCATOR_TEXT_BYTES
    .saturating_sub(UNIXSOCK_STREAM_SCHEME.len() + 1);

#[cfg(any(feature = "serial", feature = "unixpipe", feature = "unixsock-stream"))]
impl<const N: usize> LinkPath<N> {
    /// No path: what a value that names none holds in its place (a serial line of pins).
    pub const EMPTY: Self = Self {
        bytes: [0; N],
        len: 0,
    };

    /// Whether the path is empty, which [`Self::new`] never makes.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The path `path`, or `None` when it is empty or longer than `N` bytes.
    pub fn new(path: &str) -> Option<Self> {
        let mut bytes = [0u8; N];
        bytes
            .get_mut(..path.len())
            .filter(|_| !path.is_empty())?
            .copy_from_slice(path.as_bytes());
        Some(Self {
            bytes,
            len: path.len(),
        })
    }

    /// The path's text.
    pub fn as_str(&self) -> &str {
        // The bytes were a `&str`'s, whole, so they are UTF-8.
        core::str::from_utf8(self.bytes.get(..self.len).unwrap_or_default()).unwrap_or_default()
    }
}

#[cfg(any(feature = "serial", feature = "unixpipe", feature = "unixsock-stream"))]
impl<const N: usize> core::fmt::Debug for LinkPath<N> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(self.as_str(), f)
    }
}

/// The locator of a link over a pair of named FIFOs on this host, as zenoh's unixpipe link reads
/// one: `unixpipe/<path>[#file_mask=<n>]`, the base path the link's FIFOs are named after and the
/// mode they are created with (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @
/// `pub const FILE_ACCESS_MASK: &str = "file_mask";`). The grammar is the session core's
/// (`wz_session_core::locator_grammar`), read and written there for this engine and the heap
/// profile's leaf alike.
#[cfg(feature = "unixpipe")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixpipeLocator {
    /// The base path of the link's FIFOs.
    pub path: UnixpipePath,
    /// The mode the FIFOs are created with, as written; `None` when the locator names none and
    /// the opener's default applies.
    pub file_mask: Option<u32>,
}

#[cfg(feature = "unixpipe")]
impl UnixpipeLocator {
    /// Write zenoh's text of the locator into `out`: the scheme, the path and the mask the
    /// locator is read back with.
    fn write<W: TextOut>(&self, out: &mut W) {
        out.push_str(UNIXPIPE_SCHEME);
        out.push_str("/");
        write_unixpipe_path_with_config(out, self.path.as_str(), self.file_mask);
    }
}

/// The locator of a link over a Unix-domain stream socket, as zenoh's unixsock-stream link reads
/// one: `unixsock-stream/<path>`, the path taken verbatim, with no key of its own
/// (`io/zenoh-links/zenoh-link-unixsock_stream/src/lib.rs` @
/// `pub fn get_unix_path_as_string(address: Address<'_>) -> String {`).
#[cfg(feature = "unixsock-stream")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixsockLocator {
    /// The path of the socket.
    pub path: UnixsockPath,
}

#[cfg(feature = "unixsock-stream")]
impl UnixsockLocator {
    /// Write zenoh's text of the locator into `out`: the scheme and the path.
    fn write<W: TextOut>(&self, out: &mut W) {
        out.push_str(UNIXSOCK_STREAM_SCHEME);
        out.push_str("/");
        out.push_str(self.path.as_str());
    }
}

/// The scheme of a link over a vsock socket, as zenoh names it
/// (`io/zenoh-links/zenoh-link-vsock/src/lib.rs` @ `pub const VSOCK_LOCATOR_PREFIX: &str = "vsock";`).
#[cfg(feature = "vsock")]
pub const VSOCK_SCHEME: &str = wz_session_core::endpoint::Scheme::Vsock.as_str();

/// The locator of a link over a vsock socket, as zenoh's vsock link reads one:
/// `vsock/<cid>:<port>`, a context and a port, each a number or one of the kernel's names for one
/// (`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @
/// `pub fn get_vsock_addr(address: Address<'_>) -> ZResult<VsockAddr> {`). Written with both as
/// numbers, so the text dials again what it names.
#[cfg(feature = "vsock")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsockLocator {
    /// The context: a machine's id, or `VMADDR_CID_ANY` for any of this machine's.
    pub cid: u32,
    /// The port: a number, or `VMADDR_PORT_ANY` for one the kernel chooses.
    pub port: u32,
}

#[cfg(feature = "vsock")]
impl VsockLocator {
    /// Write zenoh's text of the locator into `out`: the scheme and the address.
    fn write<W: TextOut>(&self, out: &mut W) {
        out.push_str(VSOCK_SCHEME);
        out.push_str("/");
        self.write_address(out);
    }

    /// Write the address alone, `<cid>:<port>`, the name a link's end has after the scheme.
    pub fn write_address<W: TextOut>(&self, out: &mut W) {
        out.push_u64(u64::from(self.cid));
        out.push_str(":");
        out.push_u64(u64::from(self.port));
    }
}

/// The locator of a QUIC link, as zenoh's QUIC links read one:
/// `quic/<address>:<port>[?multistream=<v>;mixed_rel=<v>]` for a streamed link, the socket address
/// the connection is made to and the two keys that choose the application protocols it offers
/// (`io/zenoh-link-commons/src/quic/unicast.rs` @ `fn compute_alpn_protocols(`), and
/// `quic/<address>:<port>?rel=0` for a link of the connection's datagrams alone. The keys are the
/// session core's to read (`QuicStreams::from_metadata`), so this engine and the heap profile's
/// reader take the same values.
#[cfg(feature = "quic")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuicLocator {
    /// The end the link reaches.
    pub at: SocketAddr,
    /// How the link carries its frames, as its keys chose it.
    pub carriage: wz_session_core::locator::QuicCarriage,
}

#[cfg(feature = "quic")]
impl QuicLocator {
    /// Write zenoh's text of the locator into `out`: the IP form under the `quic` scheme, with
    /// `rel=0` for a link of datagrams as upstream writes that link's own locator, and for a
    /// streamed link each key whose value is not its default, in the order upstream reads them, so
    /// a locator read back from its text offers what this one offers.
    fn write<W: TextOut>(&self, out: &mut W) {
        use wz_session_core::locator::{QuicCarriage, QuicStreamChoice, QuicStreams};
        let streams = match self.carriage {
            QuicCarriage::Streams(streams) => streams,
            QuicCarriage::Datagrams => {
                quic_ends(true, self.at, self.at).write_src(out);
                return;
            }
        };
        quic_ends(false, self.at, self.at).write_src(out);
        let value = |choice: QuicStreamChoice| match choice {
            QuicStreamChoice::Disabled => "0",
            QuicStreamChoice::Enabled => "1",
            QuicStreamChoice::Auto => "auto",
        };
        let keys = [
            (
                "multistream",
                streams.multistream,
                QuicStreams::DEFAULT.multistream,
            ),
            (
                "mixed_rel",
                streams.mixed_rel,
                QuicStreams::DEFAULT.mixed_rel,
            ),
        ];
        let mut separator = "?";
        for (key, choice, default) in keys {
            if choice != default {
                out.push_str(separator);
                out.push_str(key);
                out.push_str("=");
                out.push_str(value(choice));
                separator = ";";
            }
        }
    }
}

/// The ends of a QUIC link from `local` to `peer`, of datagrams alone when `datagrams` says so:
/// a streamed link's are written with no keys, as upstream writes a QUIC link's ends, the streams
/// it offers being its dial's and its listener's; a link of datagrams writes `rel=0` on each.
#[cfg(feature = "quic")]
pub fn quic_ends<'a>(
    datagrams: bool,
    local: SocketAddr,
    peer: SocketAddr,
) -> wz_session_core::link::LinkEnds<'a> {
    wz_session_core::link::LinkEnds::ip(quic_kind(datagrams), local, peer)
}

/// The kind of a QUIC link, of datagrams alone when `datagrams` says so.
#[cfg(feature = "quic")]
pub(crate) const fn quic_kind(datagrams: bool) -> wz_session_core::link::LinkKind {
    use wz_session_core::link::LinkKind;
    if datagrams {
        LinkKind::QuicDatagram
    } else {
        LinkKind::Quic
    }
}

/// Whether both ends of a QUIC link from `local` to `peer` ([`quic_ends`]) are written in the
/// bound the build's reader keeps them in
/// ([`LinkEndpoints::BOUND`](wz_session_core::link::LinkEndpoints::BOUND)), as
/// [`crate::udp_link::ends_fit`] asks of an IP link's.
#[cfg(feature = "quic")]
pub fn quic_ends_fit(datagrams: bool, local: SocketAddr, peer: SocketAddr) -> bool {
    wz_session_core::link::LinkEndpoints::BOUND.is_none_or(|bound| {
        bound >= LONGEST_QUIC_ENDS_LEN
            || [local, peer].into_iter().all(|at| {
                let mut text = FixedText::<LONGEST_QUIC_ENDS_LEN>::new();
                quic_ends(datagrams, at, at).write_src(&mut text);
                text.demanded() <= bound
            })
    })
}

#[cfg(feature = "serial")]
impl SerialLocator {
    /// The line as the grammar writes it.
    pub fn address(&self) -> SerialAddress<'_> {
        self.line.address()
    }

    /// Write zenoh's text of the locator into `out`: the scheme, the line and the config the
    /// locator is read back from.
    fn write<W: TextOut>(&self, out: &mut W) {
        out.push_str(SERIAL_SCHEME);
        out.push_str("/");
        write_serial_address_with_config(out, self.address(), self.baudrate, self.options);
    }
}

impl Locator {
    /// The locator of a link of `proto` to `at`.
    pub const fn ip(proto: LinkProto, at: SocketAddr) -> Self {
        Self::Ip(IpLocator { proto, at })
    }

    /// A UDP locator.
    pub const fn udp(at: SocketAddr) -> Self {
        Self::ip(LinkProto::Udp, at)
    }

    /// A TCP locator.
    pub const fn tcp(at: SocketAddr) -> Self {
        Self::ip(LinkProto::Tcp, at)
    }

    /// A TLS locator.
    pub const fn tls(at: SocketAddr) -> Self {
        Self::ip(LinkProto::Tls, at)
    }

    /// A WebSocket locator.
    #[cfg(feature = "ws")]
    pub const fn ws(at: SocketAddr) -> Self {
        Self::Ws(WsLocator { at })
    }

    /// A QUIC locator that offers `streams`.
    #[cfg(feature = "quic")]
    pub const fn quic(at: SocketAddr, streams: wz_session_core::locator::QuicStreams) -> Self {
        Self::quic_carrying(at, wz_session_core::locator::QuicCarriage::Streams(streams))
    }

    /// A QUIC locator whose link carries its frames as `carriage` says.
    #[cfg(feature = "quic")]
    pub const fn quic_carrying(
        at: SocketAddr,
        carriage: wz_session_core::locator::QuicCarriage,
    ) -> Self {
        Self::Quic(QuicLocator { at, carriage })
    }

    /// A DTLS locator.
    #[cfg(feature = "dtls")]
    pub const fn dtls(at: SocketAddr) -> Self {
        Self::Dtls(DtlsLocator { at })
    }

    /// The kind of link this locator names, with none of the end it reaches.
    pub const fn kind(self) -> LocatorKind {
        match self {
            Self::Ip(ip) => LocatorKind::Ip(ip.proto),
            #[cfg(feature = "serial")]
            Self::Serial(_) => LocatorKind::Serial,
            #[cfg(feature = "ws")]
            Self::Ws(_) => LocatorKind::Ws,
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe(_) => LocatorKind::Unixpipe,
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream(_) => LocatorKind::UnixsockStream,
            #[cfg(feature = "vsock")]
            Self::Vsock(_) => LocatorKind::Vsock,
            #[cfg(feature = "quic")]
            Self::Quic(_) => LocatorKind::Quic,
            #[cfg(feature = "dtls")]
            Self::Dtls(_) => LocatorKind::Dtls,
        }
    }

    /// The locator of an IP link, or `None` for a link of another kind, which a stack of IP links
    /// alone refuses as [`LinkOpenError::Unsupported`].
    pub const fn as_ip(self) -> Option<IpLocator> {
        match self {
            Self::Ip(ip) => Some(ip),
            #[cfg(feature = "serial")]
            Self::Serial(_) => None,
            #[cfg(feature = "ws")]
            Self::Ws(_) => None,
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe(_) => None,
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream(_) => None,
            #[cfg(feature = "vsock")]
            Self::Vsock(_) => None,
            #[cfg(feature = "quic")]
            Self::Quic(_) => None,
            #[cfg(feature = "dtls")]
            Self::Dtls(_) => None,
        }
    }

    /// The locator of a serial link, or `None` for a link of another kind.
    #[cfg(feature = "serial")]
    pub const fn as_serial(self) -> Option<SerialLocator> {
        match self {
            Self::Serial(serial) => Some(serial),
            _ => None,
        }
    }

    /// The locator of a WebSocket link, or `None` for a link of another kind.
    #[cfg(feature = "ws")]
    pub const fn as_ws(self) -> Option<WsLocator> {
        match self {
            Self::Ws(ws) => Some(ws),
            _ => None,
        }
    }

    /// The locator of a unixpipe link, or `None` for a link of another kind.
    #[cfg(feature = "unixpipe")]
    pub const fn as_unixpipe(self) -> Option<UnixpipeLocator> {
        match self {
            Self::Unixpipe(unixpipe) => Some(unixpipe),
            _ => None,
        }
    }

    /// The locator of a unixsock-stream link, or `None` for a link of another kind.
    #[cfg(feature = "unixsock-stream")]
    pub const fn as_unixsock_stream(self) -> Option<UnixsockLocator> {
        match self {
            Self::UnixsockStream(unixsock) => Some(unixsock),
            _ => None,
        }
    }

    /// The locator of a vsock link, or `None` for a link of another kind.
    #[cfg(feature = "vsock")]
    pub const fn as_vsock(self) -> Option<VsockLocator> {
        match self {
            Self::Vsock(vsock) => Some(vsock),
            _ => None,
        }
    }

    /// The locator of a QUIC link, or `None` for a link of another kind.
    #[cfg(feature = "quic")]
    pub const fn as_quic(self) -> Option<QuicLocator> {
        match self {
            Self::Quic(quic) => Some(quic),
            _ => None,
        }
    }

    /// The locator of a DTLS link, or `None` for a link of another kind.
    #[cfg(feature = "dtls")]
    pub const fn as_dtls(self) -> Option<DtlsLocator> {
        match self {
            Self::Dtls(dtls) => Some(dtls),
            _ => None,
        }
    }

    /// zenoh's text of the locator, the [`Display`](core::fmt::Display) text, written without
    /// `core::fmt` into text that holds the longest locator of every kind the build carries.
    pub fn text(&self) -> FixedText<LONGEST_LOCATOR_LEN> {
        let mut text = FixedText::new();
        match self {
            Self::Ip(ip) => ip.write(&mut text),
            #[cfg(feature = "serial")]
            Self::Serial(serial) => serial.write(&mut text),
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.write(&mut text),
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe(unixpipe) => unixpipe.write(&mut text),
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream(unixsock) => unixsock.write(&mut text),
            #[cfg(feature = "vsock")]
            Self::Vsock(vsock) => vsock.write(&mut text),
            #[cfg(feature = "quic")]
            Self::Quic(quic) => quic.write(&mut text),
            #[cfg(feature = "dtls")]
            Self::Dtls(dtls) => dtls.write(&mut text),
        }
        text
    }
}

/// The longest IPv4 locator text, 25 bytes: every scheme is three letters, and the widest end is
/// `255.255.255.255:65535`. It is the least [`MAX_LOCATOR_LEN`](caps::MAX_LOCATOR_LEN) may
/// be, because every link of this engine is an IP link and every stack it runs over carries
/// IPv4: a build whose bound could not name an IPv4 end could name no end at all.
pub const LONGEST_IPV4_LOCATOR_LEN: usize = "tcp/255.255.255.255:65535".len();

/// The longest IP locator text, 62 bytes: an IPv6 end with every group written out and the widest
/// scope, `tcp/[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535`. A bound below it still
/// builds; where the build's pair of locators is held to the bound (`session-slot`), a link with
/// an end longer than it is refused where it is admitted ([`crate::udp_link::ends_fit`]).
pub const LONGEST_IP_LOCATOR_LEN: usize =
    "tcp/[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535".len();

/// The longest serial locator text: `serial/`, the longest line, and every config key written
/// with its widest value.
#[cfg(feature = "serial")]
pub const LONGEST_SERIAL_LOCATOR_LEN: usize = SERIAL_SCHEME.len()
    + 1
    + longest(&[SERIAL_PATH_LEN, "4294967295.4294967295".len()])
    + "#baudrate=4294967295;exclusive=false;tout=18446744073709551615;release_on_close=false".len();

/// The longest unixpipe locator text: `unixpipe/`, the longest base path, and the widest mask.
#[cfg(feature = "unixpipe")]
pub const LONGEST_UNIXPIPE_LOCATOR_LEN: usize =
    UNIXPIPE_SCHEME.len() + 1 + UNIXPIPE_PATH_LEN + "#file_mask=4294967295".len();

/// The longest unixsock-stream locator text: `unixsock-stream/` and the longest path.
#[cfg(feature = "unixsock-stream")]
pub const LONGEST_UNIXSOCK_LOCATOR_LEN: usize =
    UNIXSOCK_STREAM_SCHEME.len() + 1 + UNIXSOCK_PATH_LEN;

/// The longest vsock locator text: `vsock/` and two numbers of ten digits about a `:`.
#[cfg(feature = "vsock")]
pub const LONGEST_VSOCK_LOCATOR_LEN: usize = VSOCK_SCHEME.len() + 1 + 10 + 1 + 10;

/// The longest text of a QUIC address, `quic/` and the widest IPv6 end: one letter longer than an
/// IP link's, its scheme being four.
#[cfg(feature = "quic")]
const LONGEST_QUIC_ADDRESS_LEN: usize =
    "quic/[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535".len();

/// The longest text of a QUIC link's end ([`quic_ends`]): the widest address with the `rel=0` a
/// link of datagrams writes on it.
#[cfg(feature = "quic")]
pub const LONGEST_QUIC_ENDS_LEN: usize = LONGEST_QUIC_ADDRESS_LEN + "?rel=0".len();

/// The longest QUIC locator text: the widest address and both keys at their widest written value. A
/// key at its default is not written, so `multistream`, whose default is `auto`, is written at
/// most as one digit; a locator of datagrams writes `rel=0` alone, which is shorter.
#[cfg(feature = "quic")]
pub const LONGEST_QUIC_LOCATOR_LEN: usize =
    LONGEST_QUIC_ADDRESS_LEN + "?multistream=0;mixed_rel=auto".len();

/// The longest locator text of every kind of link the build carries, which [`Locator::text`]
/// writes into.
pub const LONGEST_LOCATOR_LEN: usize = longest(&[
    LONGEST_IP_LOCATOR_LEN,
    #[cfg(feature = "serial")]
    LONGEST_SERIAL_LOCATOR_LEN,
    #[cfg(feature = "unixpipe")]
    LONGEST_UNIXPIPE_LOCATOR_LEN,
    #[cfg(feature = "unixsock-stream")]
    LONGEST_UNIXSOCK_LOCATOR_LEN,
    #[cfg(feature = "vsock")]
    LONGEST_VSOCK_LOCATOR_LEN,
    #[cfg(feature = "quic")]
    LONGEST_QUIC_LOCATOR_LEN,
    #[cfg(feature = "dtls")]
    LONGEST_DTLS_LOCATOR_LEN,
]);

/// The longest DTLS locator text: the longest IP end under a scheme one letter longer than the
/// three of [`LONGEST_IP_LOCATOR_LEN`].
#[cfg(feature = "dtls")]
pub const LONGEST_DTLS_LOCATOR_LEN: usize = LONGEST_IP_LOCATOR_LEN + 1;

/// The largest of `lens`, for the constants above.
const fn longest(lens: &[usize]) -> usize {
    match lens {
        [first, rest @ ..] => {
            let rest = longest(rest);
            if *first > rest {
                *first
            } else {
                rest
            }
        }
        [] => 0,
    }
}

const _: () = assert!(
    caps::MAX_LOCATOR_LEN >= LONGEST_IPV4_LOCATOR_LEN,
    "MAX_LOCATOR_LEN cannot hold an IPv4 locator such as udp/255.255.255.255:65535 (25 bytes)"
);

/// zenoh's text of the locator, `<scheme>/a.b.c.d:port` or `<scheme>/[ipv6]:port` for an IP link:
/// [`Locator::text`], which holds every locator the build carries whole, so printing one carries
/// no `core::net` formatting.
impl core::fmt::Display for Locator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.text().finish().map_err(|_| core::fmt::Error)?)
    }
}

/// Where a port of the session is reached, as another node is told it: the end the port is bound
/// to and the `?metadata` its endpoint states, as upstream names a listener to the nodes it
/// gossips to and answers (`io/zenoh-link-commons/src/listener.rs` @ `value.endpoint.metadata(),`):
/// a node that dials a port of a band offers the band. A build that reads no metadata
/// (`endpoint-metadata`) listens on no endpoint that states any, and this holds the end alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortLocator<'a> {
    at: Locator,
    #[cfg(feature = "endpoint-metadata")]
    metadata: &'a str,
    #[cfg(not(feature = "endpoint-metadata"))]
    metadata: core::marker::PhantomData<&'a str>,
}

impl PortLocator<'_> {
    /// The port bound to `at`, whose endpoint was written as `endpoint`.
    pub fn of(at: Locator, endpoint: &str) -> PortLocator<'_> {
        #[cfg(not(feature = "endpoint-metadata"))]
        let _ = endpoint;
        PortLocator {
            at,
            #[cfg(feature = "endpoint-metadata")]
            metadata: wz_session_core::endpoint::read_endpoint(endpoint).metadata,
            #[cfg(not(feature = "endpoint-metadata"))]
            metadata: core::marker::PhantomData,
        }
    }

    /// The end the port is bound to.
    pub fn at(&self) -> Locator {
        self.at
    }

    /// The same port reached at `at`: an end its unspecified address stands for.
    pub fn reached_at(self, at: Locator) -> Self {
        Self { at, ..self }
    }
}

impl core::fmt::Display for PortLocator<'_> {
    #[cfg(not(feature = "endpoint-metadata"))]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.at.fmt(f)
    }

    /// The end's text with each pair the endpoint states that the end's own text does not: a kind
    /// of link its locator names by a key (`quic/...?rel=0`) states that key itself.
    #[cfg(feature = "endpoint-metadata")]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use wz_session_core::locator_grammar::pairs;
        let text = self.at.text();
        let text = text.finish().map_err(|_| core::fmt::Error)?;
        let own = wz_session_core::endpoint::read_endpoint(text);
        f.write_str(own.locator)?;
        let mut opens = '?';
        if !own.metadata.is_empty() {
            write!(f, "{opens}{}", own.metadata)?;
            opens = ';';
        }
        for (key, value) in pairs(self.metadata).flatten() {
            if !pairs(own.metadata).flatten().any(|(named, _)| named == key) {
                write!(f, "{opens}{key}={value}")?;
                opens = ';';
            }
        }
        if !own.config.is_empty() {
            write!(f, "#{}", own.config)?;
        }
        Ok(())
    }
}

/// The two halves of one session link, as a stack opens them: the outbound half
/// the session's action bundle sends through and the inbound half the drive loop
/// pumps. One object often is both (Zephyr's socket driver); lwIP's are two
/// (its stack handle, pumped, and its UDP driver, read).
///
/// Absent under `session-slot`: its sink is an `Rc` of a driver, and a link on that
/// profile is a driver moved into a slot of the session table with a pump over a
/// handle to it (fixed-memory step S9c; `wz_session_lwip::session_host::SessionHost`).
#[cfg(not(feature = "session-slot"))]
pub struct OpenedLink<
    P: SharedPump<N>,
    N: crate::link_cells::CountKind = crate::link_cells::OneTask,
> {
    /// What the session's actions send through: the one owner of the cell the link's driver lives
    /// in (`crate::link_cells`), which lets the link go, of the type the pump names for it
    /// ([`SharedPump::Sink`]).
    sink: core::mem::ManuallyDrop<crate::link_cells::CellOwner<P::Sink, N>>,
    /// What the drive loop services and takes datagrams from: a reference on the value `sink`
    /// owns, dropped before it (`Drop`). Declared after it: a pump first lays a stack's pump out
    /// across words of its own, which every move of an opened link then reassembles.
    pump: core::mem::ManuallyDrop<P>,
}

#[cfg(not(feature = "session-slot"))]
impl<P: SharedPump<N>, N: crate::link_cells::CountKind> Drop for OpenedLink<P, N> {
    fn drop(&mut self) {
        // SAFETY: each half is dropped once, here, and neither is read after: the pump first, as
        // it reads what the sink owns.
        unsafe {
            core::mem::ManuallyDrop::drop(&mut self.pump);
            core::mem::ManuallyDrop::drop(&mut self.sink);
        }
    }
}

/// The two halves are handed out apart only by an unsafe call: the pump reads the link the sink
/// owns through a reference that counts nothing (`crate::link_cells::CellOwner::reference`), so a
/// pump kept past its sink would read a value let go of. Borrowed, either may be read.
#[cfg(not(feature = "session-slot"))]
impl<P: SharedPump<N>, N: crate::link_cells::CountKind> OpenedLink<P, N> {
    /// The link of `pump` and `sink`.
    ///
    /// # Safety
    ///
    /// `pump` reads only what `sink` owns, and only while it lives: what a reference
    /// `sink.reference()` made answers, kept by the pump alone.
    pub unsafe fn new(sink: crate::link_cells::CellOwner<P::Sink, N>, pump: P) -> Self {
        Self {
            sink: core::mem::ManuallyDrop::new(sink),
            pump: core::mem::ManuallyDrop::new(pump),
        }
    }

    /// What the session's actions send through.
    pub fn sink(&self) -> &crate::link_cells::CellOwner<P::Sink, N> {
        &self.sink
    }

    /// What the drive loop services and takes datagrams from.
    pub fn pump(&self) -> &P {
        &self.pump
    }

    /// The sink alone, the pump let go of first: what a holder that sends through the link and
    /// never pumps it keeps.
    pub fn into_sink(self) -> crate::link_cells::CellOwner<P::Sink, N> {
        let mut this = core::mem::ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so each half is taken or dropped once, the pump first.
        unsafe {
            core::mem::ManuallyDrop::drop(&mut this.pump);
            core::mem::ManuallyDrop::take(&mut this.sink)
        }
    }

    /// The two halves, apart: the sink and the pump.
    ///
    /// # Safety
    ///
    /// The pump is read only while the sink lives: its holder drops it, or never reads it again,
    /// before the sink is dropped.
    pub unsafe fn into_parts(self) -> (crate::link_cells::CellOwner<P::Sink, N>, P) {
        let mut this = core::mem::ManuallyDrop::new(self);
        // SAFETY: `this` is never dropped, so each half is taken once; the caller's contract keeps
        // the pump's reads within the sink's life.
        unsafe {
            (
                core::mem::ManuallyDrop::take(&mut this.sink),
                core::mem::ManuallyDrop::take(&mut this.pump),
            )
        }
    }
}

/// A link as a reference on its cell can be read behind the table of [`SessionDatagramLink`]: what
/// keeps a link to wait on it reads it so whatever type the stack's links are read as by the session
/// that pumps them (`crate::faces::WireParts`).
#[cfg(not(feature = "session-slot"))]
pub trait DynLink: SessionDatagramLink + 'static {
    /// `link` read behind the table of [`LinkReadiness`] alone, as a face's place keeps it.
    fn ref_into_facts<N: crate::link_cells::CountKind>(
        link: crate::link_cells::CellRef<Self, N>,
    ) -> crate::link_cells::CellRef<dyn LinkReadiness, N>;

    /// `link` read behind the table of [`SessionDatagramLink`].
    fn ref_into_dyn<N: crate::link_cells::CountKind>(
        link: crate::link_cells::CellRef<Self, N>,
    ) -> crate::link_cells::CellRef<dyn SessionDatagramLink, N>;
}

/// A link of a type of its own is read behind its type's table.
#[cfg(not(feature = "session-slot"))]
impl<T: SessionDatagramLink + 'static> DynLink for T {
    fn ref_into_facts<N: crate::link_cells::CountKind>(
        link: crate::link_cells::CellRef<Self, N>,
    ) -> crate::link_cells::CellRef<dyn LinkReadiness, N> {
        // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
        unsafe { link.unsize(|value| -> core::ptr::NonNull<dyn LinkReadiness> { value }) }
    }

    fn ref_into_dyn<N: crate::link_cells::CountKind>(
        link: crate::link_cells::CellRef<Self, N>,
    ) -> crate::link_cells::CellRef<dyn SessionDatagramLink, N> {
        // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
        unsafe { link.unsize(|value| -> core::ptr::NonNull<dyn SessionDatagramLink> { value }) }
    }
}

/// A link already read behind the table is read so as it is.
#[cfg(not(feature = "session-slot"))]
impl DynLink for dyn SessionDatagramLink {
    fn ref_into_facts<N: crate::link_cells::CountKind>(
        link: crate::link_cells::CellRef<Self, N>,
    ) -> crate::link_cells::CellRef<dyn LinkReadiness, N> {
        // SAFETY: the closure is the upcasting coercion of the pointer it is handed to the
        // link's supertrait.
        unsafe { link.unsize(|value| -> core::ptr::NonNull<dyn LinkReadiness> { value }) }
    }

    fn ref_into_dyn<N: crate::link_cells::CountKind>(
        link: crate::link_cells::CellRef<Self, N>,
    ) -> crate::link_cells::CellRef<dyn SessionDatagramLink, N> {
        link
    }
}

/// What a session's actions send through, as the owner of its cell, can be sent through behind the
/// table of [`BoxedLinkDriver`], for a holder of sinks of more than one type.
#[cfg(not(feature = "session-slot"))]
pub trait DynSink: BoxedLinkDriver + 'static {
    /// `sink`, the one owner of the sink's cell, sent through behind the table of
    /// [`BoxedLinkDriver`].
    fn owner_into_dyn_sink<N: crate::link_cells::CountKind>(
        sink: crate::link_cells::CellOwner<Self, N>,
    ) -> crate::link_cells::CellOwner<dyn BoxedLinkDriver, N>;
}

/// A driver of a type of its own is sent through behind its type's table.
#[cfg(not(feature = "session-slot"))]
impl<T: BoxedLinkDriver + 'static> DynSink for T {
    fn owner_into_dyn_sink<N: crate::link_cells::CountKind>(
        sink: crate::link_cells::CellOwner<Self, N>,
    ) -> crate::link_cells::CellOwner<dyn BoxedLinkDriver, N> {
        // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
        unsafe { sink.unsize(|value| -> core::ptr::NonNull<dyn BoxedLinkDriver> { value }) }
    }
}

/// A sink already behind the table is sent through so as it is.
#[cfg(not(feature = "session-slot"))]
impl DynSink for dyn BoxedLinkDriver {
    fn owner_into_dyn_sink<N: crate::link_cells::CountKind>(
        sink: crate::link_cells::CellOwner<Self, N>,
    ) -> crate::link_cells::CellOwner<dyn BoxedLinkDriver, N> {
        sink
    }
}

/// A sink type that holds a link no stack opened, `X`, beside the stack's links: what a composer
/// that makes a link of its own (a group's send socket) hands the session's actions, so they send
/// through it as the stack's links' sessions send through theirs. A closed set holds it as the
/// variant it adds for it (`crate::link_body::LinkBody::Added`), so the walk a session sends with
/// is one instance for both; the driver's trait holds any driver behind its table.
#[cfg(not(feature = "session-slot"))]
pub trait HoldsLink<X, N: crate::link_cells::CountKind>: DynSink {
    /// `link` in a cell of the heap, held by its one owner, the sink the session's actions send
    /// through, of this type, and a reference on the link as its own type, read while the owner
    /// lives. `None`, with `link` let go of, when the heap refuses the cell.
    ///
    /// # Safety
    ///
    /// The reference, and every copy of it, is read only while the owner lives
    /// (`crate::link_cells::CellOwner::reference`'s contract, which the caller takes on).
    unsafe fn hold(link: X) -> Option<HeldLink<Self, X, N>>;
}

/// A link a sink type holds beside the stack's links ([`HoldsLink::hold`]): the cell's owner, of
/// the sink type, and a reference on the link as its own type.
#[cfg(not(feature = "session-slot"))]
pub type HeldLink<S, X, N> = (
    crate::link_cells::CellOwner<S, N>,
    crate::link_cells::CellRef<X, N>,
);

/// The driver's trait holds a driver of any type behind its table, in a cell of its own.
#[cfg(not(feature = "session-slot"))]
impl<X: BoxedLinkDriver + 'static, N: crate::link_cells::CountKind> HoldsLink<X, N>
    for dyn BoxedLinkDriver
{
    unsafe fn hold(link: X) -> Option<HeldLink<Self, X, N>> {
        let whole = crate::link_cells::CellRc::<X, N>::try_on_heap(link)?;
        // SAFETY: the cell was made just now, and `whole` is its one handle.
        let owner = unsafe { crate::link_cells::CellOwner::of_only_unchecked(whole) };
        // SAFETY: the caller's contract is the reference's.
        let typed = unsafe { owner.reference() };
        Some((X::owner_into_dyn_sink(owner), typed))
    }
}

/// What a stack's pump ([`SessionLinks::Pump`]) is once whatever reads the link shares it: one
/// reference on the link's cell, counting nothing, whose copies the session's gates over the link,
/// its loop and the face that waits on it read the same link through while the sink, its owner
/// ([`OpenedLink::sink`]), lives, which a debug build asserts at each read, of the type the link
/// is read as ([`Self::Link`]). The link is behind one pointer and not two, and read as the type
/// the pump names: a stack whose links are one closed type has them read as that type, with no
/// table.
#[cfg(not(feature = "session-slot"))]
pub trait SharedPump<N: crate::link_cells::CountKind = crate::link_cells::OneTask>:
    SessionDatagramLink + Sized + 'static
{
    /// The type the shared handle reads the link as.
    type Link: ?Sized + DynLink;

    /// The type the session's actions send through the link as ([`OpenedLink::sink`]): the
    /// stack's own type where its set of links is closed, the driver's trait where it is open.
    type Sink: ?Sized + DynSink;

    /// The pump as the one reference its readers share.
    fn share(self) -> crate::link_cells::CellRef<Self::Link, N>;

    /// A second pump on the link this one reads.
    ///
    /// # Safety
    /// The answer is read only while the link this pump reads lies where it lies: its holder lets
    /// it go, or never reads it again, before the link is let go of.
    unsafe fn again(&self) -> Self;
}

/// Where an open writes the link it makes ([`SessionLinks::open_initiator_in`]): asked for by the
/// open once it has its link to write, after it let go of what it held while it made it (a dial's
/// own cell), and written whole there before the open answers that it wrote it. A place the
/// holder keeps (a row's) answers itself; a holder that keeps each link in a cell of its own
/// claims the cell when it is asked ([`CellPlace`]), so an open that writes nothing claims none.
#[cfg(not(feature = "session-slot"))]
pub trait BodyPlace<B> {
    /// The place to write the link in: refused as the holder has none, which the open answers
    /// with, letting go of what it made the link of.
    fn place(&mut self) -> Result<&mut MaybeUninit<B>, LinkOpenError>;
}

#[cfg(not(feature = "session-slot"))]
impl<B> BodyPlace<B> for MaybeUninit<B> {
    fn place(&mut self) -> Result<&mut MaybeUninit<B>, LinkOpenError> {
        Ok(self)
    }
}

/// The place of a link a holder keeps in a cell of `cells`: the cell claimed when the open asks
/// for it ([`BodyPlace::place`]), given back when it is let go of unwritten.
#[cfg(not(feature = "session-slot"))]
pub struct CellPlace<'c, K, N: crate::link_cells::CountKind> {
    cells: &'c N::Cells,
    claim: Option<crate::link_cells::CellClaim<K, N>>,
}

#[cfg(not(feature = "session-slot"))]
impl<'c, K, N: crate::link_cells::CountKind> CellPlace<'c, K, N> {
    /// A place in a cell of `cells`, none claimed yet.
    pub fn of(cells: &'c N::Cells) -> Self {
        Self { cells, claim: None }
    }

    /// The cell, its value written: `None` when the open never asked for it.
    ///
    /// # Safety
    /// The open the place was handed to wrote a whole `K` in it (it answered that it did).
    pub unsafe fn written(self) -> Option<crate::link_cells::CellRc<K, N>> {
        // SAFETY: the caller's contract: the claim's place holds a whole `K`.
        self.claim.map(|claim| unsafe { claim.written() })
    }
}

#[cfg(not(feature = "session-slot"))]
impl<K, N: crate::link_cells::CountKind> BodyPlace<K> for CellPlace<'_, K, N> {
    fn place(&mut self) -> Result<&mut MaybeUninit<K>, LinkOpenError> {
        let claim = match self.claim.take() {
            Some(claim) => claim,
            None => crate::link_cells::CellRc::<K, N>::try_claim_of(self.cells)?,
        };
        Ok(self.claim.insert(claim).place())
    }
}

/// What an open that may write nothing yet hands back ([`LinkBody::held`]): the link it wrote,
/// `None` where it wrote nothing, beside a value of the open's own.
#[cfg(not(feature = "session-slot"))]
pub type HeldOpen<P, N, T> = (Option<OpenedLink<P, N>>, T);

/// The value a link of a stack is in the place its holder hands the stack's opens
/// ([`SessionLinks::Body`]), and how a holder that keeps each link in a cell of its own (an owned
/// session, a test) places it there and reads it: the pump of the link and the cell's owner as
/// its sink ([`OpenedLink`]).
#[cfg(not(feature = "session-slot"))]
pub trait LinkBody<N: crate::link_cells::CountKind = crate::link_cells::OneTask>:
    Sized + 'static
{
    /// What the drive loop pumps for the link held in a cell, and how its readers share it.
    type Pump: SharedPump<N>;

    /// The link `open` writes in the place it is handed, a cell of `cells` claimed when the open
    /// asks for it ([`CellPlace`]): refused as the open refuses, a cell it claimed given back.
    fn made(
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<Self>) -> Result<(), LinkOpenError>,
    ) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError>;

    /// [`Self::made`] for an open that may write nothing yet (a dial under way, a port with no
    /// connection waiting): `open` answers whether it wrote its place, beside a value of its own
    /// handed back with the link, `None` when it wrote nothing.
    fn held<T>(
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<Self>) -> Result<(bool, T), LinkOpenError>,
    ) -> Result<HeldOpen<Self::Pump, N, T>, LinkOpenError>;

    /// What the session's actions send through for the body at `at`, as the type the pump names
    /// ([`SharedPump::Sink`]): the link the body is, or the one its cell's owner owns.
    fn sink_at(at: NonNull<Self>) -> NonNull<<Self::Pump as SharedPump<N>>::Sink>;

    /// The pump that reads the body at `at`, a reference on it that counts nothing.
    ///
    /// # Safety
    /// `at` holds a whole body, and the pump, every copy of it and every reference made of it are
    /// read only while the body lies there: the holder of the place drops the body after them.
    unsafe fn pump_at(at: NonNull<Self>) -> Self::Pump;
}

/// A link of one type is its own body: held in a cell of that type, which its sink owns, and
/// read through a reference on it that counts nothing ([`crate::ip_link::OwnedLink`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<E, N> LinkBody<N> for E
where
    E: SessionDatagramLink + BoxedLinkDriver + 'static,
    N: crate::link_cells::CountKind,
{
    type Pump = crate::ip_link::OwnedLink<E, N>;

    fn made(
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<Self>) -> Result<(), LinkOpenError>,
    ) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        let (made, ()) = Self::held(cells, |place| open(place).map(|()| (true, ())))?;
        // An open that answers `Ok` wrote its place, so it asked for it.
        made.ok_or(LinkOpenError::Exhausted)
    }

    fn held<T>(
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<Self>) -> Result<(bool, T), LinkOpenError>,
    ) -> Result<HeldOpen<Self::Pump, N, T>, LinkOpenError> {
        let mut place = CellPlace::<E, N>::of(cells);
        let (written, value) = open(&mut place)?;
        if !written {
            return Ok((None, value));
        }
        // SAFETY: the open answered that it wrote a whole link in its place.
        let whole = unsafe { place.written() };
        Ok((whole.map(crate::ip_link::owned_opened), value))
    }

    fn sink_at(at: NonNull<Self>) -> NonNull<Self> {
        at
    }

    unsafe fn pump_at(at: NonNull<Self>) -> Self::Pump {
        // SAFETY: the caller's contract: the body lies at `at` for as long as the pump is read.
        unsafe { crate::ip_link::OwnedLink::over_place(at) }
    }
}

/// The body of a link a stack made in a cell of its own: the two handles on it as the stack
/// opened it ([`OpenedLink`]), held whole. Held in a cell of the holder's it would be a cell of a
/// cell, so a holder that keeps links in cells takes the owner it holds as the link's.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct OpenedBody<
    P: SharedPump<N>,
    N: crate::link_cells::CountKind = crate::link_cells::OneTask,
>(OpenedLink<P, N>);

/// The body of a link of a stack whose links are of more than one type: the owner of the cell
/// the stack placed the link in, read behind the tables of its traits
/// ([`crate::ip_link::OwnedOpenLink`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type HeapBody<N = crate::link_cells::OneTask> =
    OpenedBody<crate::ip_link::OwnedLink<dyn SessionDatagramLink, N>, N>;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<P: SharedPump<N>, N: crate::link_cells::CountKind> OpenedBody<P, N> {
    /// Write in `place` `opened`, a link a cell of the stack's holds already.
    pub fn write_opened(
        place: &mut dyn BodyPlace<Self>,
        opened: OpenedLink<P, N>,
    ) -> Result<(), LinkOpenError> {
        place.place()?.write(Self(opened));
        Ok(())
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<N: crate::link_cells::CountKind> HeapBody<N> {
    /// Write in `place` the link `make` writes in a cell of `cells`: refused
    /// [`LinkOpenError::Unsupported`] when `fits` says the rows of the build do not name both its
    /// ends, and as the claim of the cell or the place is.
    pub fn place<V>(
        place: &mut dyn BodyPlace<Self>,
        cells: &N::Cells,
        fits: bool,
        make: impl FnOnce(&mut MaybeUninit<V>) -> &mut V,
    ) -> Result<(), LinkOpenError>
    where
        V: SessionDatagramLink + BoxedLinkDriver + 'static,
    {
        if !fits {
            return Err(LinkOpenError::Unsupported);
        }
        let at = place.place()?;
        let whole = crate::link_cells::CellRc::<V, N>::try_claim_of(cells)?
            .made(make)
            .ok_or(LinkOpenError::Exhausted)?;
        at.write(Self(crate::ip_link::owned_open_opened(whole)));
        Ok(())
    }

    /// Write `link` in `place`, in a cell of the kind's own ([`Self::place`]).
    pub fn write<V>(place: &mut dyn BodyPlace<Self>, link: V) -> Result<(), LinkOpenError>
    where
        V: SessionDatagramLink + BoxedLinkDriver + 'static,
    {
        Self::place(place, &N::Cells::default(), true, |at| at.write(link))
    }
}

/// Where a holder keeps the link an open of its own makes (a face's dial): the open is handed a
/// place of the holder's, and what the holder is handed back owns the link written there
/// ([`Self::Made`]), so the link goes when that goes.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait MadeHold<B: LinkBody<N>, N: crate::link_cells::CountKind = crate::link_cells::OneTask> {
    /// What owns a link written in the holder's place.
    type Made;

    /// Hand `open` the holder's place, which answers whether it wrote it, beside a value of its
    /// own: the owner of the link written, `None` where it wrote nothing. `cells` are those a
    /// holder that keeps each link in a cell of its own claims the cell of
    /// ([`LinkBody::held`]); refused as the open is, or as the holder has no place.
    fn open<T>(
        &mut self,
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<B>) -> Result<(bool, T), LinkOpenError>,
    ) -> Result<(Option<Self::Made>, T), LinkOpenError>;
}

/// The holder that keeps each link in a cell of its own ([`LinkBody::held`]): a link written
/// is owned by its two handles ([`OpenedLink`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct InCell;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> MadeHold<B, N> for InCell {
    type Made = OpenedLink<B::Pump, N>;

    fn open<T>(
        &mut self,
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<B>) -> Result<(bool, T), LinkOpenError>,
    ) -> Result<(Option<Self::Made>, T), LinkOpenError> {
        B::held(cells, open)
    }
}

/// A link written in a place its holder keeps itself (a face's row), owned where it lies: the
/// link is dropped in that place when this goes, and read through references made over the place
/// that count nothing ([`LinkBody::pump_at`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct PlacedBody<B: LinkBody<N>, N: crate::link_cells::CountKind = crate::link_cells::OneTask>
{
    at: NonNull<B>,
    of: core::marker::PhantomData<(B, fn() -> N)>,
}

// SAFETY: the value owns the body it names as a field would, and nothing else reaches the place
// while it does.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe impl<B: LinkBody<N> + Send, N: crate::link_cells::CountKind> Send for PlacedBody<B, N> {}
// SAFETY: as `Send`: a shared borrow reaches the body as a shared borrow of a field would.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe impl<B: LinkBody<N> + Sync, N: crate::link_cells::CountKind> Sync for PlacedBody<B, N> {}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> PlacedBody<B, N> {
    /// The owner of the body at `at`.
    ///
    /// # Safety
    /// `at` holds a whole body nothing else owns, which stays where it lies while the answer
    /// lives.
    pub unsafe fn new(at: NonNull<B>) -> Self {
        Self {
            at,
            of: core::marker::PhantomData,
        }
    }

    /// Where the body lies.
    pub fn at(&self) -> NonNull<B> {
        self.at
    }

    /// What the session's actions send through.
    pub fn sink(&self) -> &<B::Pump as SharedPump<N>>::Sink {
        // SAFETY: the body lies at `at` while this owns it, and the borrow is this one's.
        unsafe { B::sink_at(self.at).as_ref() }
    }

    /// The pump that reads the body, a reference on it that counts nothing.
    ///
    /// # Safety
    /// The pump and every copy of it are read only while this lives.
    pub unsafe fn pump(&self) -> B::Pump {
        // SAFETY: the caller's contract.
        unsafe { B::pump_at(self.at) }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> core::ops::Deref for PlacedBody<B, N> {
    type Target = <B::Pump as SharedPump<N>>::Sink;

    fn deref(&self) -> &Self::Target {
        self.sink()
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> Drop for PlacedBody<B, N> {
    fn drop(&mut self) {
        // SAFETY: the body is whole and owned by this alone (`Self::new`), and dropped once.
        unsafe { core::ptr::drop_in_place(self.at.as_ptr()) }
    }
}

/// The place a holder keeps a link in itself (a face's row) as a [`MadeHold`]: an open writes it,
/// and the link written is owned by a [`PlacedBody`] over it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct InPlace<B>(NonNull<MaybeUninit<B>>);

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B> InPlace<B> {
    /// The hold of the place at `at`.
    ///
    /// # Safety
    /// `at` holds no link, nothing else reaches it while an open is handed this hold, and it
    /// stays where it lies while an owner of a link written there lives.
    pub unsafe fn new(at: NonNull<MaybeUninit<B>>) -> Self {
        Self(at)
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> MadeHold<B, N> for InPlace<B> {
    type Made = PlacedBody<B, N>;

    fn open<T>(
        &mut self,
        _: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<B>) -> Result<(bool, T), LinkOpenError>,
    ) -> Result<(Option<Self::Made>, T), LinkOpenError> {
        // SAFETY: the place is this hold's to write (`Self::new`).
        let (written, value) = open(unsafe { self.0.as_mut() })?;
        // SAFETY: `true` is the place written whole, which nothing else owns.
        Ok((
            written.then(|| unsafe { PlacedBody::new(self.0.cast()) }),
            value,
        ))
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<P, N> LinkBody<N> for OpenedBody<P, N>
where
    P: SharedPump<N> + 'static,
    N: crate::link_cells::CountKind,
{
    type Pump = P;

    fn made(
        cells: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<Self>) -> Result<(), LinkOpenError>,
    ) -> Result<OpenedLink<P, N>, LinkOpenError> {
        let (made, ()) = Self::held(cells, |place| open(place).map(|()| (true, ())))?;
        made.ok_or(LinkOpenError::Exhausted)
    }

    fn held<T>(
        _: &N::Cells,
        open: impl FnOnce(&mut dyn BodyPlace<Self>) -> Result<(bool, T), LinkOpenError>,
    ) -> Result<HeldOpen<P, N, T>, LinkOpenError> {
        let mut place = MaybeUninit::uninit();
        let (written, value) = open(&mut place)?;
        // SAFETY: `true` is the place written whole.
        Ok((written.then(|| unsafe { place.assume_init() }.0), value))
    }

    fn sink_at(at: NonNull<Self>) -> NonNull<P::Sink> {
        // SAFETY: the caller hands a whole body, whose owner's cell lies where it lies while the
        // body does.
        NonNull::from(&**unsafe { at.as_ref() }.0.sink())
    }

    unsafe fn pump_at(at: NonNull<Self>) -> P {
        // SAFETY: the caller's contract: the body, and the cell its owner owns, lie where they lie
        // for as long as the pump is read.
        unsafe { at.as_ref().0.pump().again() }
    }
}

/// What a dial left under way is handed to as it begins ([`SessionLinks::begin_initiator_in`]):
/// its holder's place for it ([`DialRoom`]), or what makes it the holder's own on its way there. A
/// link made in the call is handed to none.
// A type and no `dyn`: the stack that begins the dial writes it where it stays, so no body between
// the two holds a copy of it in the frame the stack's open runs under.
#[cfg(not(feature = "session-slot"))]
pub trait KeepDial<D> {
    /// Keep `dial`, which is under way.
    fn keep(self, dial: D);
}

#[cfg(not(feature = "session-slot"))]
impl<D, F: FnOnce(D)> KeepDial<D> for F {
    #[inline(always)]
    fn keep(self, dial: D) {
        self(dial);
    }
}

/// The listener `listen` hands its keeper ([`SessionLinks::listen_in`]), for a caller that takes it
/// by value: the links over the program's transport (`app_link`) and those over either of two stacks
/// (`either_links`), in the builds that hold one of them.
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    any(feature = "app-link", target_has_atomic = "ptr")
))]
pub(crate) fn listener_of<L>(
    listen: impl FnOnce(&mut dyn FnMut(L) -> Result<(), LinkOpenError>) -> Result<(), LinkOpenError>,
) -> Result<L, LinkOpenError> {
    let mut kept = None;
    listen(&mut |listener| {
        kept = Some(listener);
        Ok(())
    })?;
    kept.ok_or(LinkOpenError::Exhausted)
}

/// A holder's place for a dial, in which one begins (`begin_in_place`).
// One type for every caller that begins a dial, so a build holds each stack's begin once.
#[cfg(not(feature = "session-slot"))]
pub struct DialRoom<'a, D> {
    dial: &'a mut Option<D>,
    kept: &'a mut bool,
}

#[cfg(not(feature = "session-slot"))]
impl<D> KeepDial<D> for DialRoom<'_, D> {
    #[inline(always)]
    fn keep(self, dial: D) {
        *self.dial = Some(dial);
        *self.kept = true;
    }
}

/// Begin a dial by `begin` in `dial`, its holder's place for it, in place of the one refused that
/// lies there: under way in it, or none once the link was made in the call. A dial refused as it
/// begins leaves the place as it was.
#[cfg(not(feature = "session-slot"))]
#[inline(always)]
pub(crate) fn begin_in_place<D>(
    dial: &mut Option<D>,
    begin: impl FnOnce(DialRoom<'_, D>) -> Result<(), LinkOpenError>,
) -> Result<(), LinkOpenError> {
    let mut kept = false;
    begin(DialRoom {
        dial: &mut *dial,
        kept: &mut kept,
    })?;
    if !kept {
        *dial = None;
    }
    Ok(())
}

/// A dial a holder that keeps each link in a cell of its own began
/// ([`SessionLinks::begin_initiator`]): the
/// link it made at once, or the dial under way.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub enum HeldDial<D, B: LinkBody<N>, N: crate::link_cells::CountKind = crate::link_cells::OneTask> {
    /// The link made at once, until it is asked for.
    Made(OpenedLink<B::Pump, N>),
    /// The dial under way.
    Pending(D),
    /// The link made at once was handed out.
    Answered,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<D, B, N> HeldDial<D, B, N>
where
    D: PendingDial<B, N>,
    B: LinkBody<N>,
    N: crate::link_cells::CountKind,
{
    /// The dial `begin` begins in the place it is handed, a cell of `cells` claimed when it asks
    /// for it ([`LinkBody::held`]): refused as `begin` refuses, a cell it claimed given back.
    pub fn begin(
        cells: &N::Cells,
        begin: impl FnOnce(DialRoom<'_, D>, &mut dyn BodyPlace<B>) -> Result<(), LinkOpenError>,
    ) -> Result<Self, LinkOpenError> {
        let (made, dial) = B::held(cells, |place| {
            let mut dial = None;
            begin_in_place(&mut dial, |room| begin(room, place))?;
            Ok((dial.is_none(), dial))
        })?;
        Ok(Self::of(dial, made))
    }

    /// The dial left under way, or none where the link was made at once: `made`, held in a cell
    /// of the holder's.
    pub fn of(dial: Option<D>, made: Option<OpenedLink<B::Pump, N>>) -> Self {
        match (dial, made) {
            (Some(dial), _) => Self::Pending(dial),
            (None, Some(made)) => Self::Made(made),
            (None, None) => Self::Answered,
        }
    }

    /// The link made at once, the first time it is asked, or the answer of the dial under way, its
    /// link held in a cell of the dial's ([`PendingDial::poll`]); `None` while it is being made
    /// and after it answered.
    pub fn poll(&mut self) -> Option<Result<OpenedLink<B::Pump, N>, LinkOpenError>> {
        if let Self::Pending(dial) = self {
            return dial.poll();
        }
        match core::mem::replace(self, Self::Answered) {
            Self::Made(made) => Some(Ok(made)),
            _ => None,
        }
    }

    /// The dial under way, `None` for one whose link was made at once.
    pub fn pending(&self) -> Option<&D> {
        match self {
            Self::Pending(dial) => Some(dial),
            _ => None,
        }
    }
}

/// The storage of the rows of a session's links over a program's transport and the count of the
/// memory it lies in, as the session lends them to its stack ([`SessionLinks::lend_program_queues`]):
/// what the stack keeps of them keeps the memory.
#[cfg(all(feature = "app-link", not(feature = "session-slot")))]
pub type LentRows = wz_session_core::app_link_table::KeptQueues<crate::kept::KeptHold>;

/// Where a stack's one wake is made ([`SessionLinks::lend_wake`]): in memory `memory` keeps, the
/// session's image, of which the wake and every waker of it hold a count, so a waker the program
/// keeps past the session keeps the memory.
#[cfg(all(feature = "app-link", not(feature = "session-slot")))]
pub struct WakePlace {
    /// The wake's place.
    pub at: core::ptr::NonNull<u8>,
    /// A count of the memory the place lies in.
    pub memory: crate::kept::KeptHold,
}

/// What a session's plan reads of its links before it is handed them: the bytes of a cell that
/// holds any link they open, whether each link claims a cell, and whether they keep a table of
/// their links' queues. The constants of a stack's type ([`Self::of_type`]), or for a stack that
/// chooses one of two at run time the chosen one's, so links made where the session keeps them
/// are laid out for before they are made.
#[cfg(not(feature = "session-slot"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinksShape {
    /// [`SessionLinks::link_cell_bytes`].
    pub cell_bytes: usize,
    /// [`SessionLinks::links_take_cells`].
    pub take_cells: bool,
    /// [`SessionLinks::program_queues`].
    #[cfg(feature = "app-link")]
    pub program_queues: bool,
    /// [`SessionLinks::wake_bytes`].
    #[cfg(feature = "app-link")]
    pub wake_bytes: usize,
}

#[cfg(not(feature = "session-slot"))]
impl LinksShape {
    /// The shape of every stack of type `L`, a type that chooses no stack at run time.
    pub const fn of_type<L: SessionLinks<N>, N: crate::link_cells::CountKind>() -> Self {
        #[cfg(feature = "app-link")]
        const {
            Self::wake_lies_in_an_arena::<L, N>()
        };
        Self {
            cell_bytes: L::LINK_CELL_BYTES,
            take_cells: L::LINKS_TAKE_CELLS,
            #[cfg(feature = "app-link")]
            program_queues: L::PROGRAM_QUEUES,
            #[cfg(feature = "app-link")]
            wake_bytes: L::WAKE_LAYOUT.size(),
        }
    }

    /// The shape `links` answer.
    pub fn of<L: SessionLinks<N>, N: crate::link_cells::CountKind>(links: &L) -> Self {
        #[cfg(feature = "app-link")]
        const {
            Self::wake_lies_in_an_arena::<L, N>()
        };
        Self {
            cell_bytes: links.link_cell_bytes(),
            take_cells: links.links_take_cells(),
            #[cfg(feature = "app-link")]
            program_queues: links.program_queues(),
            #[cfg(feature = "app-link")]
            wake_bytes: links.wake_bytes(),
        }
    }

    /// Refuse to build over a stack whose wake asks a stricter alignment than an arena's, which a
    /// session lays the wake's bytes on.
    #[cfg(feature = "app-link")]
    const fn wake_lies_in_an_arena<L: SessionLinks<N>, N: crate::link_cells::CountKind>() {
        assert!(
            L::WAKE_LAYOUT.align() <= wz_session_core::bounded::ARENA_ALIGN,
            "the links' wake lies on an arena's alignment"
        );
    }

    /// The shape of two stacks held side by side, each link placed in a cell of either's: cells
    /// large enough for the larger, what either claims or keeps, and a place for the larger wake,
    /// which the stack that asks it is lent (`EitherLinks`'s `lend_wake`).
    pub const fn beside(self, other: Self) -> Self {
        Self {
            cell_bytes: crate::link_cells::larger_cell(self.cell_bytes, other.cell_bytes),
            take_cells: self.take_cells || other.take_cells,
            #[cfg(feature = "app-link")]
            program_queues: self.program_queues || other.program_queues,
            #[cfg(feature = "app-link")]
            wake_bytes: crate::link_cells::larger_cell(self.wake_bytes, other.wake_bytes),
        }
    }
}

/// What a stack that hands no part of a dial's `endpoint` on but its locator refuses of it: an
/// option of the link's socket it states (`crate::stream_link::refuse_stated_options`), as the stack
/// applies none, and a NIC it names, as the stack binds no socket to one. Nothing of a dial no
/// endpoint names.
///
/// Absent under `session-slot`, with [`SessionLinks`], whose dials ask it.
#[cfg(not(feature = "session-slot"))]
// Out of line: what it reads of the text is on no frame a dial of another stack stands on.
#[inline(never)]
pub(crate) fn refuse_unread_endpoint(endpoint: &str) -> Result<(), LinkOpenError> {
    crate::stream_link::refuse_stated_options(endpoint)?;
    if crate::udp_link::endpoint_interface(endpoint).is_some() {
        return Err(LinkOpenError::Unsupported);
    }
    Ok(())
}

/// What a network stack gives a session shell that is written once for all of
/// them: the means to open the two ends of a UDP session link.
///
/// This is the seam a node that LISTENS and DIALS needs, where
/// [`SessionDatagramLink`] is the seam a loop that DRIVES one link needs. The
/// admin node is the first user: it accepts one session on a port and dials
/// whatever endpoints a host writes, and neither is any stack's business but the
/// socket under it.
///
/// Absent under `session-slot`, with [`OpenedLink`] (see there).
///
/// `N` is how the handles on a link's parts are counted (`crate::link_cells::CountKind`): a
/// stack serves the sessions whose lock kind counts them so (`LockKind::LinkCount`).
#[cfg(not(feature = "session-slot"))]
pub trait SessionLinks<N: crate::link_cells::CountKind = crate::link_cells::OneTask> {
    /// The value a link of this stack is, written whole in the place its holder hands every open
    /// ([`Self::open_initiator_in`]): the link itself for a stack whose links are of one type, the
    /// owner of a cell of the heap for a stack whose links are of more than one ([`HeapBody`]).
    /// The holder keeps the place and drops the value in it.
    type Body: LinkBody<N, Pump = Self::Pump>;

    /// What the drive loop pumps for a link this stack opened, and how whatever reads the link
    /// shares it ([`SharedPump`]).
    type Pump: SharedPump<N>;

    /// A dial this stack began and left under way ([`Self::begin_initiator_in`]), held by value
    /// where the session holds its face: one type for each stack, so a dial is neither boxed nor
    /// called through a table of its own. [`Dialled`] for a stack whose dials do not wait.
    type Dial: PendingDial<Self::Body, N> + 'static;

    /// The transport of a group this stack joins ([`Self::open_group`]): one type for every group
    /// it joins, which the group's session holds by value and calls with no table between.
    /// [`NoGroup`](crate::group_transport::NoGroup) for a stack that joins none. Its half that
    /// receives is of a type it names too, which the session holds apart from its senders.
    #[cfg(feature = "alloc")]
    type Group: crate::group_transport::SplitGroup + 'static;
    /// The transport of a group this stack joins: none is joined in a build with no allocator.
    #[cfg(not(feature = "alloc"))]
    type Group: crate::group_transport::GroupTransport + 'static;

    /// The port this stack listens on ([`Self::open_listener`]): one type for every port it
    /// opens, which the listening face holds by value. [`NoListener`] for a stack that listens on
    /// nothing.
    type Listener: LinkListener<Self::Body, N> + 'static;

    /// Whether the stack opens links to an IPv6 end. `false` for a stack built without IPv6:
    /// what reads an endpoint for it refuses a bracketed address as one it never dials and reads
    /// IPv4 text alone, so an image of such a stack carries no reader of IPv6 text. A constant,
    /// for that reason, as `Bind::IPV6` is on the slot profile.
    const IPV6: bool = true;

    /// Whether every datagram link the stack opens can hold a sender that waits in place for its
    /// room on a link that paces its fragments (`udp_link::DatagramSocket::HOLDS`): `true` for a
    /// stack that opens no datagram link, which holds no sender back. A build whose senders wait in
    /// place refuses the `datagram-fragment-pacing` policy over a stack that answers `false`.
    #[cfg(feature = "fragment-pacing")]
    const DATAGRAMS_HOLD: bool = true;

    /// Whether every group the stack joins holds a sender that waits on its socket for a group
    /// that paces its fragments (`group_transport::GroupJoiner::HOLDS`): `true` for a stack that
    /// joins no group. A session whose group keeps nothing its socket refused (its
    /// `multicast-send-hold` policy off) refuses the `datagram-fragment-pacing` policy over a
    /// stack that answers `false`.
    #[cfg(feature = "fragment-pacing")]
    const GROUPS_HOLD: bool = true;

    /// Whether the stack's network answers a host name with its addresses ([`Self::resolve`]).
    /// `false`, the default, for a network without a resolver: the dial of a name over it is
    /// refused before any link is begun (`wz_session_core::transport_refusal::DialRefused::NoResolver`).
    const RESOLVES: bool = false;

    /// Whether the stack opens a link over a stream: a `tcp/` or `tls/` link, or a stream of a
    /// stack composed beside it. `false` for a stack of datagram sockets alone, whose links never
    /// frame past their link's MTU, so a session's plan holds each link's transmit slot at that MTU
    /// and not at the whole batch. `true`, the default, for a stack that may open one.
    const STREAMS: bool = true;

    /// The addresses the host `name` stands for on the stack's network, each at its port, written
    /// to the front of `found` in the order its resolver answers them: how many, `0` for none
    /// (`crate::udp_link::DatagramSocket::resolve`). Blocks for as long as the resolver takes,
    /// so it is asked as a dial begins and never on a link's way. The default answers none.
    fn resolve(
        &self,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        let _ = (name, found);
        0
    }

    /// Whether the network a dial over this value runs on answers a host name, which a dial's
    /// plan reads its endpoint's text by (`crate::dial::begin`). A value of one network answers
    /// [`Self::RESOLVES`]; a value that is one of several stacks answers the one it chose, since
    /// the type's constant answers for any of them, and an address read for a resolver goes to
    /// one the chosen stack may not have.
    #[inline(always)]
    fn resolves(&self) -> bool {
        Self::RESOLVES
    }

    /// The waits of this stack's links ([`LinkWaits`]): what every handle its links, ports and
    /// groups name ([`WaitOn`]) is waited on with. The heap profile's, as
    /// [`SessionDatagramLink::input_wait`] is.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Waits: LinkWaits + Clone + 'static;

    /// The waits of this stack's links, which a session takes once when it opens and makes every
    /// wait of its links' with.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn waits(&self) -> Self::Waits;

    /// A UDP link that accepts, written in `place`: bound on `port`, with no peer until the
    /// first `InitSyn` it takes names one. `place` is written exactly when the answer is `Ok`.
    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError>;

    /// A link that dials `to`, written in `place`: on a port the stack picks, with every send
    /// going to the end it names. A protocol the stack has no link for is
    /// [`LinkOpenError::Unsupported`]. `place` is written exactly when the answer is `Ok`.
    fn open_initiator_in(
        &self,
        to: Locator,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError>;

    /// The cells a holder that keeps each link in a cell of its own places them in
    /// ([`LinkBody::made`]): the ones the session lent the stack ([`Self::lend_cells`]), which
    /// its ports take theirs of too, and the heap's where it lent none. The default is the kind's
    /// own, as for a stack that keeps none it was lent.
    fn link_cells(&self) -> N::Cells {
        N::Cells::default()
    }

    /// [`Self::open_acceptor_in`] for a holder that keeps the link in a cell of its own, one of
    /// [`Self::link_cells`]: [`LinkOpenError::Exhausted`] past them, the stack not asked.
    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        Self::Body::made(&self.link_cells(), |place| {
            self.open_acceptor_in(port, place)
        })
    }

    /// [`Self::open_initiator_in`] for a holder that keeps the link in a cell of its own, one of
    /// [`Self::link_cells`]: [`LinkOpenError::Exhausted`] past them, the stack not asked.
    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump, N>, LinkOpenError> {
        Self::Body::made(&self.link_cells(), |place| {
            self.open_initiator_in(to, place)
        })
    }

    /// [`Self::begin_initiator_in`] for a holder that keeps the link in a cell of its own, one of
    /// [`Self::link_cells`], claimed as the stack asks for it and given back when the dial is left
    /// under way.
    fn begin_initiator(
        &self,
        to: Locator,
    ) -> Result<HeldDial<Self::Dial, Self::Body, N>, LinkOpenError> {
        HeldDial::begin(&self.link_cells(), |keep, place| {
            self.begin_initiator_in(to, keep, place)
        })
    }

    /// The most rows the session takes of the stack: the `links` links it may hold at once and the
    /// `ports` it opens (each endpoint it listens on, each group it joins), told at the open before
    /// its buffers are lent ([`Self::lend_buffers`]), so a stack that keeps a table of them takes
    /// its room once, there, and grows it for no link or port opened later. The default ignores
    /// them, as a stack that keeps no such table does.
    fn count_rows(&mut self, links: usize, ports: usize) {
        let _ = (links, ports);
    }

    /// Whether a stack of this type keeps a table of rows that hold its links' queues, as a
    /// transport the program supplies does (`crate::app_link`), whose session then lends the
    /// table the rows' storage at its open ([`Self::lend_program_queues`]). A constant of the
    /// type, read where no stack is at hand, as by a plan laid out when the build is compiled. The
    /// default keeps none.
    #[cfg(feature = "app-link")]
    const PROGRAM_QUEUES: bool = false;

    /// [`Self::PROGRAM_QUEUES`] of this stack, and for a stack that chooses one of two at run
    /// time (`crate::either_links::EitherLinks`) the chosen one's.
    #[cfg(feature = "app-link")]
    fn program_queues(&self) -> bool {
        Self::PROGRAM_QUEUES
    }

    /// The storage of the rows of the stack's table of its links' queues, laid out in the memory
    /// the session reserved when it opened, one row for each link and group it may hold: every
    /// link the stack opens from now on, and every one the program accepts on a listener it opens,
    /// takes a row of it, and one that finds every row held is [`LinkOpenError::Exhausted`],
    /// never one that allocates. The default ignores it, as a stack that keeps no such table does.
    #[cfg(feature = "app-link")]
    fn lend_program_queues(&mut self, queues: LentRows) {
        let _ = queues;
    }

    /// The bytes and alignment of the one wake the stack's waits park on, which a session lays out
    /// in the memory it reserves and lends the stack before it opens a link
    /// ([`Self::lend_wake`]): none, a layout of no bytes, for a stack that makes no wake of its
    /// own.
    #[cfg(feature = "app-link")]
    const WAKE_LAYOUT: core::alloc::Layout = core::alloc::Layout::new::<()>();

    /// The bytes of [`Self::WAKE_LAYOUT`], and for a stack that chooses one of two at run time
    /// (`crate::either_links::EitherLinks`) the chosen one's: a session of links that make no wake
    /// lays out no place for one, whatever the stack it did not choose makes.
    #[cfg(feature = "app-link")]
    fn wake_bytes(&self) -> usize {
        Self::WAKE_LAYOUT.size()
    }

    /// Make the stack's wake in `place`, which every link the stack opens from now on and every
    /// waiter on its links waits on: `Err` with the bytes a wake of the heap takes when a stack
    /// that makes one there has no room for it. The default makes none, as a stack that makes no
    /// wake of its own.
    ///
    /// # Safety
    /// `place.at` is aligned and valid for writes of [`Self::WAKE_LAYOUT`], and used by nothing
    /// else while a count of its memory is held.
    #[cfg(feature = "app-link")]
    unsafe fn lend_wake(&mut self, place: WakePlace) -> Result<(), usize> {
        let _ = place;
        Ok(())
    }

    /// The session's word, in which the stack counts the calls into the program each link it opens
    /// from now on makes ([`LinkWaits::calls_program_for`]). The default counts none, as a stack that
    /// calls no program does. A stack that counts them shows when none is
    /// ([`LinkWaits::between_calls`]).
    ///
    /// # Safety
    /// `word` stays where it is, valid for reads and writes as an atomic, until the stack and every
    /// link it opened are dropped.
    #[cfg(feature = "app-link")]
    unsafe fn lend_word(
        &mut self,
        word: core::ptr::NonNull<wz_session_core::app_link_table::LinkCallsWord>,
    ) {
        let _ = word;
    }

    /// Make the stack's wake of the heap, as [`Self::lend_wake`] makes it in a place: the wake of
    /// the second of two stacks over the one place a session lends them. `Err` with the bytes the
    /// wake takes when the heap has no room for it. The default makes none.
    #[cfg(feature = "app-link")]
    fn lend_heap_wake(&mut self) -> Result<(), usize> {
        Ok(())
    }

    /// Where the buffers of every link the stack opens from now on are taken, for the session the
    /// links serve ([`CountKind::Buffers`](crate::link_cells::CountKind::Buffers)): tables the
    /// session laid out in the memory it reserved when it opened, a receive buffer and outbound
    /// storage for each link it may hold, or the heap, where it lent none or where the kind's
    /// buffers are the heap's alone. A stack lent tables opens each link over a buffer of each,
    /// and a link the tables have no buffer left for is [`LinkOpenError::Exhausted`], never one
    /// that allocates; told before the session listens, so a listener it opens after takes them
    /// too. The default ignores them: a stack whose links bring buffers of their own (an lwIP
    /// pool, a test network) keeps them.
    fn lend_buffers(&mut self, tables: N::Buffers) {
        let _ = tables;
    }

    /// The bytes of a cell that holds any link a stack of this type opens (`crate::link_cells`), a
    /// constant of the type: what a session's arena lays the cells of its link table out with, read
    /// where no stack is at hand, as by a plan laid out when the build is compiled. The default,
    /// `0`, is a stack that places each link on the heap.
    const LINK_CELL_BYTES: usize = 0;

    /// The bytes of a cell that holds any link this stack opens: [`Self::LINK_CELL_BYTES`], and for
    /// a stack that chooses one of two at run time (`crate::either_links::EitherLinks`) the chosen
    /// one's.
    fn link_cell_bytes(&self) -> usize {
        Self::LINK_CELL_BYTES
    }

    /// Whether each link these links open, dialled or taken off a port, claims a cell of the
    /// session's table ([`Self::lend_cells`]) beside the place its holder writes it in: a driver
    /// behind the link's handle, or a dial's handshake kept apart until it makes the link. A stack
    /// that writes each link whole in its holder's place (a face's row) claims none for its links,
    /// only for its ports, so a session's arena lays a cell out for each link it may hold only where
    /// this says so. A constant of the type, read where no stack is at hand, as
    /// [`Self::LINK_CELL_BYTES`] is.
    const LINKS_TAKE_CELLS: bool = true;

    /// [`Self::LINKS_TAKE_CELLS`], and for a stack that chooses one of two at run time
    /// (`crate::either_links::EitherLinks`) the chosen one's.
    fn links_take_cells(&self) -> bool {
        Self::LINKS_TAKE_CELLS
    }

    /// Where every link a holder of these links places in a cell of its own from now on is placed
    /// ([`Self::link_cells`]), and every port the stack opens that takes a cell, for the session the
    /// links serve
    /// ([`CountKind::Cells`](crate::link_cells::CountKind::Cells)): in a cell of a table the
    /// session lent, where a link that finds none free is [`LinkOpenError::Exhausted`] and none is
    /// placed on the heap; on the heap where it lent none, or where the kind's cells are the
    /// heap's alone; refused where it lent none and the kind's cells are a lent table's alone.
    /// The default ignores it, as a stack whose `link_cell_bytes` is `0` does.
    fn lend_cells(&mut self, cells: N::Cells) {
        let _ = cells;
    }

    /// Whether every stream link the stack makes from now on, dialled or taken off a port, reads a
    /// handshake message longer than its buffer through, the extensions its session does not run
    /// passed over ([`StreamFlow::read_handshakes_through`]), or ends on it as zenoh-pico's link
    /// does: the `handshake-sieve` policy of the session the links serve, told before the session
    /// dials or listens. A stack told nothing reads them through. The default ignores it, as a
    /// stack whose links read no stream does.
    ///
    /// [`StreamFlow::read_handshakes_through`]: crate::stream_link::StreamFlow::read_handshakes_through
    #[cfg(feature = "handshake-sieve")]
    fn read_handshakes_through(&mut self, through: bool) {
        let _ = through;
    }

    /// The most every link the stack makes from now on keeps of the interfaces its stack names:
    /// `bounds`, what the process's runtime lends, at most the build's, told before the session
    /// dials. A link whose set is past them tells none, as one past the build's does. A stack
    /// told nothing holds its links to the build's ([`InterfaceBounds::BUILD`]). The default
    /// ignores it, as a stack whose links name no interface does.
    ///
    /// [`InterfaceBounds::BUILD`]: wz_session_core::link::InterfaceBounds::BUILD
    #[cfg(feature = "link-interfaces")]
    fn hold_interfaces_to(&mut self, bounds: wz_session_core::link::InterfaceBounds) {
        let _ = bounds;
    }

    /// Whether a dial over the stack from now on reads the address its endpoint writes with wz's
    /// reader and hands the resolver names alone, or hands the resolver every host it names, as
    /// zenoh-pico hands each to `getaddrinfo`: the `dial-address-reader` policy of the session
    /// the links serve, told before the session dials, which a dial's plan reads
    /// ([`Self::reads_dial_addresses`]). The default ignores it, as a stack whose network
    /// resolves no name does, where a dial reads an address alone either way.
    #[cfg(feature = "dial-address-reader")]
    fn read_dial_addresses(&mut self, reads: bool) {
        let _ = reads;
    }

    /// Whether a dial over the stack reads the address its endpoint writes with wz's reader, as
    /// the stack was told ([`Self::read_dial_addresses`]). `true`, the default, for a stack told
    /// nothing.
    #[cfg(feature = "dial-address-reader")]
    fn reads_dial_addresses(&self) -> bool {
        true
    }

    /// Where every udp port the stack opens from now on keeps its peers and the datagrams it
    /// sorted for them, and reads and holds those datagrams until the links of their peers take
    /// them, for the session the ports serve: the rows and the slots the session lent. A peer or a
    /// datagram past the rows is dropped and counted, and a port that finds no slot free to read
    /// into is not opened; a stack whose session lent its ports nothing opens none. The bytes
    /// the heap refused when the stack cannot hold the ports' book, which refuses the session's
    /// open. The default ignores them, as a stack that opens no udp port does.
    #[cfg(feature = "udp-listen")]
    fn lend_ports(&mut self, ports: crate::udp_link::LentPorts<N::Flag>) -> Result<(), usize> {
        let _ = ports;
        Ok(())
    }

    /// Where the buffers of the multicast groups the stack joins from now on come from, for the
    /// session the groups serve
    /// ([`CountKind::Groups`](crate::link_cells::CountKind::Groups)): tables the session lent, a
    /// receive buffer and a link's ring for each group it may join, which a group joined claims
    /// and their tables have again as the group's halves are dropped, a group that finds every one
    /// held being [`LinkOpenError::Exhausted`]; or the lengths of each group's buffers of its own,
    /// by the session's group batch. The default ignores it, as a stack that joins no group does; a
    /// stack never given one gives a joined group the transport's own buffer.
    fn lend_groups(&mut self, groups: N::Groups) {
        let _ = groups;
    }

    /// Have the links the stack dials from now on wake `waker` whenever a call other than a
    /// link's read moves its work where no wait on its input finds it: a QUIC connection's input
    /// a write over it took off its socket into its stack, where only the link's read finds it.
    /// The session's wake is what the node gives, before it dials, so a wait over its links ends
    /// for that work as it ends for their input. The ports take it apart
    /// ([`LinkListener::wake_on_progress`]). The default keeps nothing: a stack whose links'
    /// work every wait on their input finds.
    #[cfg(feature = "quic")]
    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        let _ = waker;
    }

    /// [`Self::open_initiator_in`], begun without waiting for the link's connection to be made: a
    /// link made at once is written in `place`, and a dial left under way is handed to `keep`,
    /// whose holder asks it again ([`PendingDial::poll_in`]) until its link is made or refused, so
    /// a dial that is slow to be answered or refused (a stream's connect) does not hold whoever
    /// holds the session meanwhile. The default makes the link here, as [`Self::open_initiator_in`]
    /// does, which is the answer of a stack whose dials do not wait.
    fn begin_initiator_in(
        &self,
        to: Locator,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        let _ = keep;
        self.open_initiator_in(to, place)
    }

    /// [`Self::begin_initiator_in`] of `to` as one address of `peer`, the endpoint a dial of the
    /// session reaches (`crate::dial`): what every dial of an endpoint begins its link with. A
    /// stack whose links name no peer of their own (a datagram, a plain stream) opens at the
    /// address alone, the provided form; a stack that carries a secure channel hands `peer` to it,
    /// which checks the server by the host the endpoint names and takes that endpoint's material,
    /// and a stack that wraps another hands `peer` on. The provided form refuses an endpoint
    /// that names the NIC its socket is bound to (`crate::udp_link::endpoint_interface`), as a stack
    /// that hands no text on binds no socket by it.
    fn begin_initiator_for(
        &self,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
        keep: impl KeepDial<Self::Dial>,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        refuse_unread_endpoint(peer.endpoint())?;
        self.begin_initiator_in(to, keep, place)
    }

    /// A listener on `at`, which yields one link for each connection a peer opens to it. A stack
    /// that does not listen, or not for the locator's protocol, is
    /// [`LinkOpenError::Unsupported`]: the default, so a stack that never accepts a stream
    /// writes nothing here.
    #[cfg(feature = "alloc")]
    fn open_listener(&self, at: Locator) -> Result<Self::Listener, LinkOpenError> {
        let _ = at;
        Err(LinkOpenError::Unsupported)
    }

    /// [`Self::open_listener`] on `at` for `endpoint`, the text the session listens on: what the
    /// session calls for every port, as [`Self::begin_initiator_for`] is for a dial. `row` is the
    /// endpoint's among those the session listens on, by which a secure link finds the material
    /// of the endpoint, or `None` for a port no row of the session's holds. A stack that listens on
    /// a stream it sizes by the endpoint hands both on
    /// (`StreamDial::listen_for`); the provided form refuses an endpoint that states an
    /// option of its socket (`crate::stream_link::refuse_stated_options`), as a stack that hands no
    /// text on applies none.
    #[cfg(feature = "alloc")]
    fn open_listener_for(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        let _ = row;
        crate::stream_link::refuse_stated_options(endpoint)?;
        self.open_listener(at)
    }

    /// [`Self::open_listener_for`], its listener handed to `keep`, which writes it where its holder
    /// keeps it: what a session opens each of its ports by. The provided form makes the listener in
    /// this frame; a stack whose listen runs its program's code under it makes the listener once
    /// that code returned.
    #[cfg(feature = "alloc")]
    #[inline(never)]
    fn listen_in(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
        keep: impl FnOnce(Self::Listener) -> Result<(), LinkOpenError>,
    ) -> Result<(), LinkOpenError> {
        keep(self.open_listener_for(at, endpoint, row)?)
    }

    /// The multicast group `group` names, joined: the halves of the transport ([`Self::Group`]) a
    /// group session runs over, made apart, opened as the session's link when the session takes it. `group` is the endpoint
    /// as `wz_session_core::group_locator::parse_group_locator` read it, once, for every stack;
    /// `endpoint` is the text it was read from, which a stack whose links are a program's hands
    /// the program as written. A stack that joins no group, or not the one named, is
    /// [`LinkOpenError::Unsupported`]: the default, so a stack without groups writes nothing here.
    /// `options` is what the session states of the group beside its endpoint, and `joined` the
    /// groups it joined ([`GroupJoiner::join`](crate::group_transport::GroupJoiner::join) reads
    /// both so).
    #[cfg(feature = "alloc")]
    fn open_group(
        &self,
        endpoint: &str,
        group: &wz_session_core::group_locator::GroupLocator,
        options: crate::group_transport::GroupOptions,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<Self::Group>, LinkOpenError> {
        let _ = (endpoint, group, options, joined);
        Err(LinkOpenError::Unsupported)
    }

    /// Write in `place` the link a group joined over `sender` sends by: the stack's datagram link
    /// over the group's send socket, the group its peer, which reads nothing, as the group's
    /// receive half does, keeping a datagram that socket has no room for where `holds`
    /// ([`GroupSocket::open_link`](crate::group_transport::GroupSocket::open_link)).
    /// [`LinkOpenError::Unsupported`], the default, where the group's datagrams leave by no socket
    /// the stack's links are made over.
    #[cfg(feature = "alloc")]
    fn group_link_in(
        &self,
        sender: Self::Group,
        holds: bool,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        let _ = (sender, holds, place);
        Err(LinkOpenError::Unsupported)
    }

    /// The plan of a dial of `peer`'s endpoint (`crate::dial`), over the stack `over` names where the
    /// value holds more than one: a stack of one network plans every dial of its session, and the
    /// open refused a statement that names another
    /// (`crate::either_links::EitherLinks::Both` routes each).
    // Always inlined, so the stack's constant picks the reader where the dial is stepped.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[inline(always)]
    fn dial_plan<'a>(
        &self,
        peer: crate::stream_link::DialPeer<'a>,
        over: crate::dial::DialOver,
    ) -> crate::dial::LinkPlan<'a>
    where
        Self: Sized,
    {
        let _ = over;
        crate::dial::plan_over::<N, Self>(peer, self)
    }

    /// [`Self::begin_initiator_for`] in `dial`, its holder's place for it, on the stack that began
    /// the dial refused there, for a value that holds more than one, or the one `over` names where
    /// `dial` holds none: for each address of `peer`'s host a dial begins (`crate::dial`). The
    /// provided form is [`Self::begin_initiator_for`].
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[inline(always)]
    fn begin_initiator_as(
        &self,
        dial: &mut Option<Self::Dial>,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
        over: crate::dial::DialOver,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        let _ = over;
        begin_in_place(dial, |room| self.begin_initiator_for(to, peer, room, place))
    }

    /// [`Self::resolves`] of the stack a link stated to ride `carrier` rides (`link-settings`),
    /// which a listener's host is read for, as [`Self::dial_plan`] plans a dial by its own.
    #[cfg(all(
        feature = "link-settings",
        feature = "listen-host-names",
        feature = "alloc"
    ))]
    #[inline(always)]
    fn resolves_on(&self, carrier: wz_session_core::link_settings::LinkCarrier) -> bool {
        let _ = carrier;
        self.resolves()
    }

    /// [`Self::resolve`] by the stack a link stated to ride `carrier` rides (`link-settings`).
    #[cfg(all(feature = "link-settings", feature = "alloc"))]
    #[inline(always)]
    fn resolve_on(
        &self,
        carrier: wz_session_core::link_settings::LinkCarrier,
        name: &crate::locator_text::NamedHost<'_>,
        found: &mut [core::net::SocketAddr],
    ) -> usize {
        let _ = carrier;
        self.resolve(name, found)
    }

    /// [`Self::listen_in`] over the stack a link stated to ride `carrier` rides
    /// (`link-settings`), as [`Self::dial_plan`] plans a dial.
    #[cfg(all(feature = "link-settings", feature = "alloc"))]
    #[inline(always)]
    fn listen_on_in(
        &self,
        at: Locator,
        endpoint: &str,
        row: Option<usize>,
        carrier: wz_session_core::link_settings::LinkCarrier,
        keep: impl FnOnce(Self::Listener) -> Result<(), LinkOpenError>,
    ) -> Result<(), LinkOpenError> {
        let _ = carrier;
        self.listen_in(at, endpoint, row, keep)
    }

    /// [`Self::open_group`] over the stack a link stated to ride `carrier` rides
    /// (`link-settings`), as [`Self::dial_plan`] plans a dial.
    #[cfg(all(feature = "link-settings", feature = "alloc"))]
    fn open_group_on(
        &self,
        endpoint: &str,
        group: &wz_session_core::group_locator::GroupLocator,
        options: crate::group_transport::GroupOptions,
        carrier: wz_session_core::link_settings::LinkCarrier,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<Self::Group>, LinkOpenError> {
        let _ = carrier;
        self.open_group(endpoint, group, options, joined)
    }

    /// Name in `group` the interface it is joined on, where its endpoint leaves it to the joiner
    /// ([`GroupJoiner::choose_interface`](crate::group_transport::GroupJoiner::choose_interface)),
    /// by the stack a link stated to ride `carrier` rides (`link-settings`): whether one was named.
    /// The provided form names none; a stack that wraps another asks that one.
    #[cfg(feature = "alloc")]
    fn choose_group_interface(
        &self,
        group: &mut wz_session_core::group_locator::UdpGroup,
        #[cfg(feature = "link-settings")] carrier: wz_session_core::link_settings::LinkCarrier,
    ) -> bool {
        #[cfg(feature = "link-settings")]
        let _ = carrier;
        let _ = group;
        false
    }

    /// By what the groups these links join are told apart on a port they share
    /// ([`GroupJoiner::groups_apart`](crate::group_transport::GroupJoiner::groups_apart)): what lets
    /// a session join them. Not provided: a stack that wraps another answers what that one does,
    /// and an answer it left to a provided one would refuse groups its links tell apart.
    #[cfg(feature = "alloc")]
    fn groups_apart(&self) -> crate::group_transport::GroupsApart;
}

/// The accepting end of a stream protocol: a port a node listens on, and the links of the
/// connections that arrive on it. It is a value the node holds and polls from its loop, like the
/// slot profile's `Accept`; what it yields is the link of a connection already made, so a session
/// opened over it takes the acceptor's role at the handshake and nothing else differs from a
/// dial.
///
/// Absent under `session-slot`, with [`OpenedLink`] (see there).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait LinkListener<B: LinkBody<N>, N: crate::link_cells::CountKind = crate::link_cells::OneTask>
{
    /// The locator the listener is bound to, with the port the stack chose when the one asked
    /// for was 0.
    fn local(&self) -> Locator;

    /// Take the link of the connection waiting on the port without blocking, written in `place`
    /// when one is taken ([`Taken::Link`], and only then). [`Taken::Nothing`] when none waits,
    /// [`Taken::NoRoom`] when the stack had no socket or buffer for it (the connection is closed
    /// or stays queued, as the stack's listener says, and a later call tries again),
    /// [`Taken::Gone`] when the listener is broken for good.
    fn accept_in(&self, place: &mut dyn BodyPlace<B>) -> Taken;

    /// The cells a link the port takes is placed in by a holder that keeps it in a cell of its
    /// own ([`Self::accepted`]): those the session lent the stack that opened the port, the heap
    /// while it lent none. A port that wraps another's hands that one's.
    fn link_cells(&self) -> N::Cells {
        N::Cells::default()
    }

    /// [`Self::accept_in`] read as one value, for a caller that holds no place of its own: the
    /// link taken, held in a cell of [`Self::link_cells`] ([`LinkBody::held`]), `Ok(None)` when
    /// none waited, and the refusal otherwise ([`Taken::refused`]); no cell left is
    /// [`LinkOpenError::Exhausted`], the port not asked.
    fn accepted(&self) -> Result<Option<OpenedLink<B::Pump, N>>, LinkOpenError> {
        let (made, taken) = B::held(&self.link_cells(), |place| {
            let taken = self.accept_in(place);
            Ok((taken == Taken::Link, taken))
        })?;
        match taken.refused() {
            None => Ok(made),
            Some(refused) => Err(refused),
        }
    }

    /// What a thread other than the one that accepts waits on for a connection
    /// ([`LinkWaits::wait`]); `None` when the stack gives none, and then the node looks for one
    /// at a pace of its own. Asked at each wait, so a listener whose answer changes (one with
    /// work of its own under way, or no room for another connection) is waited on as it is now.
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// The wait of the socket the port and the links taken on it read together, each read taking
    /// what it finds for all of them: a `udp/` port's and a QUIC endpoint's. Told whatever the
    /// port itself waits on now ([`Self::input_wait`], which a `udp/` port names none of while a
    /// source waits in its book, as it may while a link is taken), so the session knows a link
    /// that shares the socket from one whose socket is its own. `None`, the default, for a port
    /// whose links each have their own.
    fn links_wait(&self) -> Option<WaitOn> {
        None
    }

    /// The node takes nothing off the port while `held`, and does again once it is not
    /// (`LinkSupervisor::hold_ports`): what a port whose socket its links read tells them of a
    /// source that waits for it hangs on. The provided form passes over it, for a port that tells
    /// its links nothing.
    #[cfg(feature = "udp-listen")]
    fn hold(&self, held: bool) {
        let _ = held;
    }

    /// What wakes the reader of the link that the one whose reader `opening` wakes puts an end to by
    /// its OpenAck: the one its peer had at the same address before it restarted there. Each waker is
    /// the one its link was given (`SessionDatagramLink::wake_on_input`), which names the link to the
    /// session that gave it. The provided form knows of none, for a port whose links each have a
    /// connection of their own.
    #[cfg(feature = "udp-listen")]
    fn link_beside(&self, opening: &core::task::Waker) -> Option<core::task::Waker> {
        let _ = opening;
        None
    }

    /// Whether a connection lies on the port only while its wait ([`Self::input_wait`]) finds it
    /// ready, so the node asks for one only after a wait did: a stream port's queue of
    /// connections. `false` for a port whose accept does work of its own, which the node asks at
    /// every step. Asked at each wait, so a port whose accept has work of its own under way only
    /// at times (a secure channel's handshake, a QUIC endpoint's) answers `false` while it has,
    /// and `true` otherwise: a session with such a port open is asked nothing at every step while
    /// none is under way.
    fn asked_when_ready(&self) -> bool {
        false
    }

    /// Whether an accept may leave work of the port's own under way that no wait it named finds:
    /// a handshake the accept begins, or sources its read sorted past the one it took. The node
    /// reads [`Self::asked_when_ready`] again after each accept of such a port, and asks it at
    /// every step once the answer turned. The provided answer is no, for a port whose answer no
    /// accept changes, so a build whose ports all answer no asks nothing after an accept.
    fn accept_may_start_work(&self) -> bool {
        false
    }

    /// Whether the port's wait ([`Self::input_wait`]) ends for room on what it names as well as
    /// for its input: a secure channel's handshake under way whose flight the stream below had no
    /// room for, which only room moves on. The provided form waits for input alone, as does every
    /// port of a build that links no secure channel (`secure-stream`).
    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        false
    }

    /// Have the port wake `waker` from now on whenever work of its own moves where no wait on
    /// its input ([`Self::input_wait`]) finds it: a connection that came, or a handshake that
    /// ended, in a call over another user of a socket they share, or input of a link it took that
    /// such a call took off the socket into the link's stack, where only the link's read finds
    /// it. The session's wake is what the node gives it, so a wait over the session's links ends
    /// for that work as it ends for their input. The provided form keeps nothing: a port whose
    /// work every wait on its input finds, or whose links tell of it, as a `udp/` port's do: a
    /// link that read a new source off the socket they share waits as a link waits for a buffer
    /// (`SessionDatagramLink::waits_for_buffer`), and the port names no wait and is asked at
    /// every step while the source waits for it ([`Self::asked_when_ready`]).
    fn wake_on_progress(&self, waker: &core::task::Waker) {
        let _ = waker;
    }

    /// How long, in milliseconds, until the listener is to be asked for a connection whatever
    /// input comes: when its stack's own next timer falls due (a QUIC endpoint's or a DTLS port's
    /// timers of the handshakes under way on its port), `None` for a listener with none. The node bounds its
    /// wait on the port ([`Self::input_wait`]) by it, and the ask that follows runs what came
    /// due.
    #[cfg(all(
        any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
        not(feature = "session-slot")
    ))]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Where the port's open stands: [`PortOpen::Listening`], the default, for a stack whose
    /// listen answers once the port listens. A stack that hears whether a port listens only after
    /// the call that opened it returned (a program's transport stepped on the caller's thread,
    /// `crate::app_link`) answers [`PortOpen::UnderWay`] until then, and [`PortOpen::Refused`]
    /// once its open failed. The node asks a port that is not listening yet at every step, and
    /// asks it for no connection before it listens.
    fn opening(&self) -> PortOpen {
        PortOpen::Listening
    }
}

/// Where the open of a port stands ([`LinkListener::opening`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortOpen {
    /// The port listens.
    Listening,
    /// The stack has not said yet whether the port listens.
    UnderWay,
    /// The stack refused the port after its listen returned: it never listened.
    Refused(LinkOpenError),
}

/// The listener of a stack that listens on nothing ([`SessionLinks::Listener`]), for the links
/// `P` counted as `N` counts them: no value of it can be made, so a stack that names it opens no
/// port. It names the stack's pump, so a listener that holds it beside another (`EitherLinks`')
/// answers for one pump alone.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct NoListener<B, N = crate::link_cells::OneTask>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> (B, N)>,
);

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> LinkListener<B, N> for NoListener<B, N> {
    fn local(&self) -> Locator {
        match self.0 {}
    }

    fn accept_in(&self, _: &mut dyn BodyPlace<B>) -> Taken {
        match self.0 {}
    }
}

/// The listener of a stack that wraps another and adds a protocol of its own: a port of the
/// wrapped stack's, or one of its own protocol's, each as its own type.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub enum ListenerBeside<A, B> {
    /// A port of the wrapped stack.
    Stack(A),
    /// A port of the wrapping stack's own protocol.
    Own(B),
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<L, N, A, B> LinkListener<L, N> for ListenerBeside<A, B>
where
    L: LinkBody<N>,
    N: crate::link_cells::CountKind,
    A: LinkListener<L, N>,
    B: LinkListener<L, N>,
{
    fn local(&self) -> Locator {
        match self {
            Self::Stack(port) => port.local(),
            Self::Own(port) => port.local(),
        }
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<L>) -> Taken {
        match self {
            Self::Stack(port) => port.accept_in(place),
            Self::Own(port) => port.accept_in(place),
        }
    }

    fn link_cells(&self) -> N::Cells {
        match self {
            Self::Stack(port) => port.link_cells(),
            Self::Own(port) => port.link_cells(),
        }
    }

    fn input_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Stack(port) => port.input_wait(),
            Self::Own(port) => port.input_wait(),
        }
    }

    fn links_wait(&self) -> Option<WaitOn> {
        match self {
            Self::Stack(port) => port.links_wait(),
            Self::Own(port) => port.links_wait(),
        }
    }

    #[cfg(feature = "udp-listen")]
    fn hold(&self, held: bool) {
        match self {
            Self::Stack(port) => port.hold(held),
            Self::Own(port) => port.hold(held),
        }
    }

    #[cfg(feature = "udp-listen")]
    fn link_beside(&self, opening: &core::task::Waker) -> Option<core::task::Waker> {
        match self {
            Self::Stack(port) => port.link_beside(opening),
            Self::Own(port) => port.link_beside(opening),
        }
    }

    fn asked_when_ready(&self) -> bool {
        match self {
            Self::Stack(port) => port.asked_when_ready(),
            Self::Own(port) => port.asked_when_ready(),
        }
    }

    fn accept_may_start_work(&self) -> bool {
        match self {
            Self::Stack(port) => port.accept_may_start_work(),
            Self::Own(port) => port.accept_may_start_work(),
        }
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        match self {
            Self::Stack(port) => port.waits_for_room(),
            Self::Own(port) => port.waits_for_room(),
        }
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        match self {
            Self::Stack(port) => port.wake_on_progress(waker),
            Self::Own(port) => port.wake_on_progress(waker),
        }
    }

    #[cfg(all(
        any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
        not(feature = "session-slot")
    ))]
    fn step_due_ms(&self) -> Option<u64> {
        match self {
            Self::Stack(port) => port.step_due_ms(),
            Self::Own(port) => port.step_due_ms(),
        }
    }

    fn opening(&self) -> PortOpen {
        match self {
            Self::Stack(port) => port.opening(),
            Self::Own(port) => port.opening(),
        }
    }
}

/// A listener a stack hands out boxed, behind the table of [`LinkListener`]: the ports of a stack
/// whose listeners are a program's (`crate::app_link`), or of one that wraps another and adds a
/// protocol of its own, whose set of links is open. Each call is the boxed listener's own.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind, T: LinkListener<B, N> + ?Sized>
    LinkListener<B, N> for alloc::boxed::Box<T>
{
    fn local(&self) -> Locator {
        (**self).local()
    }

    fn accept_in(&self, place: &mut dyn BodyPlace<B>) -> Taken {
        (**self).accept_in(place)
    }

    fn link_cells(&self) -> N::Cells {
        (**self).link_cells()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        (**self).input_wait()
    }

    fn links_wait(&self) -> Option<WaitOn> {
        (**self).links_wait()
    }

    #[cfg(feature = "udp-listen")]
    fn hold(&self, held: bool) {
        (**self).hold(held);
    }

    #[cfg(feature = "udp-listen")]
    fn link_beside(&self, opening: &core::task::Waker) -> Option<core::task::Waker> {
        (**self).link_beside(opening)
    }

    fn asked_when_ready(&self) -> bool {
        (**self).asked_when_ready()
    }

    fn accept_may_start_work(&self) -> bool {
        (**self).accept_may_start_work()
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        (**self).waits_for_room()
    }

    fn wake_on_progress(&self, waker: &core::task::Waker) {
        (**self).wake_on_progress(waker);
    }

    #[cfg(all(
        any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
        not(feature = "session-slot")
    ))]
    fn step_due_ms(&self) -> Option<u64> {
        (**self).step_due_ms()
    }

    fn opening(&self) -> PortOpen {
        (**self).opening()
    }
}

/// A dial begun and not yet answered ([`SessionLinks::begin_initiator_in`]), asked without waiting
/// whether its link has been made.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub trait PendingDial<B: LinkBody<N>, N: crate::link_cells::CountKind = crate::link_cells::OneTask>
{
    /// The link written in `place` once its connection is made, `Some(Ok(()))`; the refusal,
    /// once the other end or the stack has refused it; `None` while it is still being made, and
    /// after it has answered. `place` is written exactly when the answer is `Some(Ok(()))`.
    fn poll_in(&mut self, place: &mut dyn BodyPlace<B>) -> Option<Result<(), LinkOpenError>>;

    /// The cells the dial's link is placed in by a holder that keeps it in a cell of its own
    /// ([`Self::poll`]): those the session lent the stack that began it, the heap while it lent
    /// none. A dial that wraps another's hands that one's.
    fn link_cells(&self) -> N::Cells {
        N::Cells::default()
    }

    /// [`Self::poll_in`] for a holder that keeps the link in a cell of [`Self::link_cells`]
    /// ([`LinkBody::held`]): [`LinkOpenError::Exhausted`] when none is left, the dial not asked.
    fn poll(&mut self) -> Option<Result<OpenedLink<B::Pump, N>, LinkOpenError>> {
        let cells = self.link_cells();
        let answer = B::held(&cells, |place| match self.poll_in(place) {
            None => Ok((false, ())),
            Some(answer) => answer.map(|()| (true, ())),
        });
        match answer {
            Ok((made, ())) => made.map(Ok),
            Err(why) => Some(Err(why)),
        }
    }

    /// What a wait names the dial's answer by: an entry that ends once the stack has something to
    /// say of the dial, its connection made or refused or the next records of its handshake there,
    /// so a session that waits is woken by the answer itself and asks the dial at once. `None`, the
    /// default, for a dial the stack gives no word of: its look is paced on the session's clock,
    /// which a clock the program moves does not move while the program waits in its open, so a dial
    /// whose word comes only then would be asked never again.
    fn answer_wait(&self) -> Option<LinkWait> {
        None
    }

    /// Whether a dial of this kind may name its answer to a wait ([`Self::answer_wait`]): a stack
    /// whose dials never do leaves the gathering of such an entry, and the look a read owes the
    /// face of one it found, out of its build.
    const NAMES_ANSWER: bool = false;
}

/// The dial of a stack whose dials do not wait: every link it begins is made in the call, so no
/// dial of it is ever left under way, and none is made.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub struct Dialled<B, N = crate::link_cells::OneTask>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> (B, N)>,
);

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<B: LinkBody<N>, N: crate::link_cells::CountKind> PendingDial<B, N> for Dialled<B, N> {
    fn poll_in(&mut self, _: &mut dyn BodyPlace<B>) -> Option<Result<(), LinkOpenError>> {
        match self.0 {}
    }
}

/// The handshake role to activate the FSM with before the loop starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRole {
    /// Listen for an inbound peer (the InitSyn arrives first). Activates
    /// the FSM via the `inbound.start` event.
    Acceptor,
    /// Dial a configured peer (emit the InitSyn first). Activates the FSM
    /// via the `outbound.start` event.
    Initiator,
}

impl SessionRole {
    /// The events that activate the FSM in this role, in order.
    ///
    /// R2831 — the initiator takes TWO, as the AP's `initiator_open` does:
    /// `OutboundStart` enters LinkOpening and `LinkOpened` moves to
    /// SentInitSyn, whose entry sends the InitSyn. The UDP link is open by
    /// the time a pump exists (the driver's socket is already bound), so
    /// both are raised at once. Raising only the first left an MCU initiator
    /// in LinkOpening forever, silent on the wire; nothing drove one until
    /// the dialer did. A build with `dtls` raises the second when the link
    /// says it carries the session (`leave_link_opening`): at once for a
    /// link made from the start, once its handshake is done for a DTLS dial.
    fn activation(self) -> &'static [SessionFsmUnicastEvent] {
        match self {
            // The core states which events start an acceptor in this build: none in one without
            // `session-unicast-accept`, where the machine has no accepting role.
            SessionRole::Acceptor => wz_session_core::drive::acceptor_activation(),
            SessionRole::Initiator => &[
                SessionFsmUnicastEvent::OutboundStart,
                #[cfg(not(feature = "dtls"))]
                SessionFsmUnicastEvent::LinkOpened,
            ],
        }
    }
}

/// An initiator's machine leaves its link's opening once the link carries the session's
/// messages (`SessionDatagramLink::sealed`): `link.opened`, whose step sends the InitSyn, or
/// `link.lost` once the link failed to be made. Asked at every step of the session while it waits
/// there, which steps the link's making; the opening's own deadline
/// (`SessionTimeouts::link_open_ms`) gives up a link that is never made.
#[cfg(feature = "dtls")]
fn leave_link_opening<R, T, L>(engine: &mut SessionEngine<R, T>, link: &L, sink: &mut dyn EventSink)
where
    R: wz_session_core::link::SessionRuntime,
    T: TimeSource,
    L: SessionDatagramLink + ?Sized,
{
    if engine.get_current_state() != SessionFsmUnicastState::LinkOpening {
        return;
    }
    match link.sealed() {
        Ok(false) => {}
        Ok(true) => {
            wz_session_core::drive::step_session(engine, SessionFsmUnicastEvent::LinkOpened, sink)
        }
        Err(cause) => wz_session_core::drive::link_not_made(engine, cause, sink),
    }
}

/// R311lw — the static parameterization of one `run_session` drive: the
/// handshake-deadline budget, the FSM activation role, and the test-only
/// iteration cap, separated from the loop's live collaborators (the
/// runtime / link / actions handles + the `on_event` observer) via
/// the Introduce-Parameter-Object refactor. The unicast MCU sibling of
/// `wz_session_core::multicast_params::MulticastDriveConfig` (R311ls/R311lt):
/// it brings `run_session` within clippy's argument-count bound. All three
/// fields are `Copy`, so this owns them by value and carries no lifetime.
pub struct SessionDriveConfig {
    /// The handshake deadline budget ([`SessionTimeouts::spec_defaults`]);
    /// seeds the session's timers
    /// ([`wz_session_core::transport_timers::TransportTimers`]).
    pub timeouts: SessionTimeouts,
    /// The role to activate the FSM with before the loop starts
    /// ([`SessionRole::Acceptor`] listens for an inbound peer;
    /// [`SessionRole::Initiator`] dials the configured peer).
    pub role: SessionRole,
    /// `Some(n)` caps the loop for test determinism; `None` drives unbounded
    /// for production.
    pub max_iters: Option<usize>,
}

/// Drive one logical session over `link` to a terminal FSM state (or the
/// `config.max_iters` cap). Builds the FSM engine from `actions` via the
/// shared [`new_session_engine_in`], activates `config.role`, then polls until
/// `engine.is_in_final_state()`.
///
/// Parameters:
/// - `runtime` — the [`CoopRuntime`] whose `run_until_idle` is pumped each
///   tick (spawned keepalive workers + deadline-keyed timers).
/// - `link` — the [`SessionDatagramLink`]: serviced each tick, and the source
///   of inbound frames. Its outbound twin sits inside `actions`.
/// - `actions` — the session action bundle. Its `clock` is the one the loop
///   reads too, so the lease comparator's `now_ms` and the recorded
///   keepalive / established stamps share one epoch by construction.
/// - `config` — the static run parameterization ([`SessionDriveConfig`]).
/// - `on_event` — the per-iteration observer (`Poll` with the decoded
///   `FramePayload` batch the application dispatches, or `Lease`).
///
/// [`DriverOutcome::Refused`] at once when the pump is not made
/// ([`SessionPump::try_new`]): nothing is sent and the link is dropped.
///
/// Absent under `session-slot` with `reassembly`, where no pump is made on
/// the caller's stack with a heap table behind it: see `SessionPump::try_new`.
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
pub fn run_session<C, L, F>(
    runtime: &CoopRuntime<C>,
    link: L,
    actions: &SessionHandle<C>,
    entropy: SessionEntropy,
    config: SessionDriveConfig,
    mut on_event: F,
) -> DriverOutcome
where
    C: ClockSource,
    L: SessionDatagramLink,
    F: FnMut(IterationEvent<'_, '_>),
{
    let Some(mut pump) =
        SessionPump::try_new(runtime.clone(), link, actions.clone(), entropy, config)
    else {
        return DriverOutcome::Refused;
    };
    loop {
        // The synchronous driver owns the executor pass: nothing else is
        // driving this runtime, so spawned workers and deadline-keyed
        // timers only advance because this loop says so. `step` deliberately
        // does not do it — see its doc.
        pump.runtime().run_until_idle();
        if let Some(outcome) = pump.step(&mut on_event) {
            return outcome;
        }
    }
}

/// What a pump rejoins its link's messages in when its maker hands it nothing
/// (`SessionPump::try_new`): the link's own buffers, one for each channel its peer numbers its
/// fragments on, each at most a slot of the generated pool long, as an engine's link holds its own
/// (`reassembly_rx::SessionFaceRejoin`). A message under way waits for its next fragment with no
/// deadline, and one that finds no buffer ends the link: nothing is dropped with nobody told.
///
/// This form grows each buffer as its message is staged; with `reassembly-slots` each is a slot of
/// the `reassembly_pool_mcu` table the session owns (`ReassemblyArena`), where a fragment is read
/// where the link holds it and copied once, into its slot.
#[cfg(all(feature = "reassembly", not(feature = "reassembly-slots")))]
pub type DefaultStage = FaceRejoin<
    PEER_CHANNELS,
    MCU_REASSEMBLY_SLOT_SIZE,
    HeapStaging<PEER_CHANNELS, MCU_REASSEMBLY_SLOT_SIZE>,
>;

/// See the form of growable chains.
#[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
pub type DefaultStage = FaceRejoin<MCU_REASSEMBLY_SLOTS, MCU_REASSEMBLY_SLOT_SIZE, ReassemblyArena>;

/// Without `reassembly` a pump rejoins no fragment and holds no buffer.
#[cfg(not(feature = "reassembly"))]
pub type DefaultStage = ();

/// What a [`SessionPump`] is built of besides the runtime it runs on, its receive and its
/// engine, handed to every builder of a pump together: the session's link, its actions (whose
/// clock the pump reads), the source it draws its handshake secrets from and its drive config.
pub struct PumpFields<
    C: ClockSource,
    L,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
    K: LockKind = crate::sync::Shared,
> {
    /// The link the session reads and writes.
    pub link: L,
    /// The link's actions.
    pub actions: SessionHandle<C, D, K>,
    /// The session's entropy source, which the engine's handshake binding holds.
    pub entropy: EntropyOf<C, D, K>,
    /// How the session is driven.
    pub config: SessionDriveConfig,
}

/// One MCU session, ready to be advanced one iteration at a time.
///
/// R2364 — extracted from `run_session`, whose body this used to be
/// inline. The extraction exists so that the sequencing of an iteration —
/// link input, parked-unit drain, inbound dispatch, handshake / lease
/// deadline, keepalive deadline — is written ONCE and both drivers share
/// it: the synchronous `run_session` loop, and `session_task`, the
/// `!Send` future that runs the session as a task ON the cooperative
/// executor via `CoopLocalSet::spawn_local`.
///
/// Generic over the link `L` it OWNS: the synchronous loop may hand it a
/// borrow-backed link, while a spawned task must be `'static` and therefore
/// hands it one that owns its shares.
///
/// `D` is the type of the driver the session sends through: the trait object by default, the
/// driver's own type for the profile whose image names it, which is what makes the calls the
/// engine's actions make through the link direct ones.
///
/// `R` is what the session's receive stages its fragments in ([`RxReassembly`]): what the pump
/// builds for itself ([`DefaultStage`]), or what its maker hands it.
///
/// `K` is how the runtime locks the values it lends the session ([`LockKind`]).
pub struct SessionPump<
    C: ClockSource,
    L: SessionDatagramLink,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
    R = DefaultStage,
    K: LockKind = crate::sync::Shared,
> {
    /// The record of the pump's one link: its session and the transport it is stepped with.
    record: LinkRecord<C, L, D, R, K>,
    /// The runtime the pump's loop runs on: its driver takes the executor's pass of it between
    /// steps ([`Self::runtime`]), and a step bounds the link's wait by its next timer.
    runtime: CoopRuntime<C, D, K>,
    /// The loop's iteration cap (`SessionDriveConfig::max_iters`).
    cap: IterCap,
    /// The gates of the link's peer, which the pump keeps for want of a row of the peer: the one
    /// its receive judges each frame of the link by.
    peer: PeerCommon<K::Word>,
}

/// The record of one link a driver steps: the link's session ([`LinkSession`]: the link, its
/// machine and through it the link's actions) and the session's transport over the link (its
/// receive: the reassembly Router its fragments are staged in and the record buffer each inbound
/// record is decoded into; and its timers, which the driver asks how long the link may wait and
/// hands the time, keeping no deadline of its own). A [`SessionPump`] holds one with the loop it
/// runs; a driver that keeps its links in rows of its own holds the record in the row and steps it
/// itself, with no loop and no runtime. Under `session-slot` it lies in the pump, and the pump in a
/// cell of a `PumpSlots` table, so a datagram costs the heap nothing.
///
/// Laid out as declared (`repr(C)`; `peer_row`, "Lines"): the end of the transport and the start of
/// the session are what each step reads.
#[repr(C)]
pub struct LinkRecord<
    C: ClockSource,
    L: SessionDatagramLink,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
    R = DefaultStage,
    K: LockKind = crate::sync::Shared,
> {
    transport: UnicastTransport<R>,
    session: LinkSession<C, L, D, K>,
}

/// The iteration cap of a pump's loop (`SessionDriveConfig::max_iters`): how many iterations it
/// made, and how many it may.
struct IterCap {
    iter: usize,
    max_iters: Option<usize>,
}

impl IterCap {
    /// A cap of `max_iters` iterations, none made; `None` caps nothing.
    const fn new(max_iters: Option<usize>) -> Self {
        Self { iter: 0, max_iters }
    }

    /// Whether the cap is reached; below it, one more iteration is counted.
    fn spent(&mut self) -> bool {
        let Some(limit) = self.max_iters else {
            return false;
        };
        if self.iter >= limit {
            return true;
        }
        self.iter = self.iter.saturating_add(1);
        false
    }
}

/// The longest the session of a link that ends at its peer's expiry goes between two asks of how
/// long is left ([`SessionDatagramLink::expiry_left_ms`]). The date is read on the host's wall
/// clock, which its administrator sets, so the time left is asked again and never trusted for
/// longer, as upstream zenoh sleeps towards an expiry (`io/zenoh-link-commons/src/tls.rs` @
/// `const MAX_SLEEP_DURATION: tokio::time::Duration = tokio::time::Duration::from_secs(600);`).
#[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
pub const EXPIRY_LOOK_MAX_MS: u64 = 600_000;

/// The session of one link, apart from the transport it is stepped with: the link it reads and its
/// machine, whose binding holds its actions and, in them, the session's clock. A [`LinkRecord`]
/// holds one beside its transport, and hands the transport to each step
/// ([`Self::service_due`], [`Self::take_input_now`]).
pub struct LinkSession<
    C: ClockSource,
    L: SessionDatagramLink,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
    K: LockKind = crate::sync::Shared,
> {
    link: L,
    /// The machine, and through its binding the link's actions ([`Self::actions`]): the one
    /// handle on them the session keeps.
    engine: SessionEngine<CoopRuntime<C, D, K>, CoopTime<C>>,
    /// `session-slot` -- the role this pump is to activate the engine with at its
    /// FIRST step, and has not yet. The profile's pump does not speak when it is
    /// built: a dialling pump's activation sends the `InitSyn`, and a pump that
    /// is built (in a cell of its table) before the task that will run it has a
    /// cell would put an `InitSyn` on the wire for a session that then cannot run.
    /// Deferred to the first step, which only a running task makes, the
    /// session's first byte leaves after every table it needs has said yes.
    #[cfg(feature = "session-slot")]
    pending_role: Option<SessionRole>,
    /// When, on the session's clock, the link is next asked how long is left before its peer's
    /// expiry ([`SessionDatagramLink::expiry_left_ms`]): 0 until the first ask, and `None` for a
    /// link that ends at no date, which is asked nothing and adds nothing to a deadline.
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    expiry_look_ms: Option<u64>,
}

impl<
        C: ClockSource,
        L: SessionDatagramLink,
        D: BoxedLinkDriver + ?Sized + 'static,
        K: LockKind,
    > SessionPump<C, L, D, DefaultStage, K>
{
    /// Build the engine, activate the configured role, and arm the
    /// handshake deadline tracker — everything `run_session` does before
    /// entering its loop.
    ///
    /// Takes its collaborators BY VALUE. Every one of them is a cheap
    /// shared handle (`CoopRuntime` is `Arc`-backed; the action bundle is
    /// `Rc`), so owning them costs a refcount
    /// and buys the `'static` that `CoopLocalSet::spawn_local` requires.
    ///
    /// R2965 (open-debt item 847) — never inlined, for the caller's STACK. The
    /// engine is built here as a local and MOVED into the pump; inlined, both
    /// slots (1160 and 1264 bytes on the microbit image) sit in the caller's
    /// frame for the life of the session, because ARMv6-M codegen does not
    /// overlay a dead temporary. Out of line, the temporary is this function's
    /// and is gone when it returns.
    ///
    /// `reassembly-slots` with `reassembly`: the session stages its fragments into a
    /// reassembly table of its OWN, allocated here once (`PoolStorage::try_owned` of
    /// `reassembly_rx`, with both features), and the pump is `None` when the heap has no
    /// room for it; every other build always makes one. [`Self::with_reassembly_arena`] takes one
    /// the image placed instead. Under `session-slot` that table is never the
    /// pump's own heap allocation, so with `reassembly` this constructor is absent
    /// and a pump is made by `PumpSlots::claim` (which places the table in the
    /// pump's cell) or by [`Self::with_reassembly_arena`].
    ///
    /// Under `session-slot` the role is NOT activated here: the first
    /// [`Self::step`] activates it, so a dialling pump's `InitSyn` leaves only
    /// once the task that steps it exists (`pending_role`).
    #[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
    #[inline(never)]
    pub fn try_new(
        runtime: CoopRuntime<C, D, K>,
        link: L,
        actions: SessionHandle<C, D, K>,
        entropy: EntropyOf<C, D, K>,
        config: SessionDriveConfig,
    ) -> Option<Self> {
        #[cfg(all(feature = "reassembly", not(feature = "reassembly-slots")))]
        let reasm = DefaultStage::new(HeapStaging::new());
        #[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
        let reasm = DefaultStage::new(ReassemblyArena::new(PoolStorage::try_owned()?));
        Some(Self::build(
            runtime,
            link,
            actions,
            entropy,
            config,
            #[cfg(feature = "reassembly")]
            reasm,
            #[cfg(not(feature = "reassembly"))]
            (),
        ))
    }

    /// `Self::new` over a reassembly arena the caller built: the image hands
    /// the session the table it placed ([`PoolStorage::Static`]), one per
    /// session, so two sessions in one program each stage into their own.
    #[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
    #[inline(never)]
    pub fn with_reassembly_arena(
        runtime: CoopRuntime<C, D, K>,
        link: L,
        actions: SessionHandle<C, D, K>,
        entropy: EntropyOf<C, D, K>,
        config: SessionDriveConfig,
        arena: ReassemblyArena,
    ) -> Self {
        let reasm = DefaultStage::new(arena);
        Self::build(runtime, link, actions, entropy, config, reasm)
    }

    /// `reassembly-slots` with `reassembly` — the buffers the session's link rejoins its
    /// messages in, and through them the arena and its table (slot accounting, the address
    /// witness of a delivered payload).
    #[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
    pub fn reassembly(&self) -> &DefaultStage {
        self.record.transport.rx().router()
    }
}

impl<
        C: ClockSource,
        L: SessionDatagramLink,
        D: BoxedLinkDriver + ?Sized + 'static,
        R: RxReassembly,
        K: LockKind,
    > SessionPump<C, L, D, R, K>
{
    /// The pump `SessionPump::try_new` builds, over a reassembly Router its maker built: one whose
    /// chains stage into buffers the session's arena lent, so the session's fragments cost the
    /// heap nothing and are bounded by the buffers' length. Never inlined, for the reason `new`
    /// is not.
    #[cfg(feature = "reassembly")]
    #[inline(never)]
    pub fn with_router(
        runtime: CoopRuntime<C, D, K>,
        link: L,
        actions: SessionHandle<C, D, K>,
        entropy: EntropyOf<C, D, K>,
        config: SessionDriveConfig,
        reasm: R,
    ) -> Self {
        Self::build(runtime, link, actions, entropy, config, reasm)
    }

    /// [`Self::with_router`] built in `place` and lent back, its Router made in its own field by
    /// `make_router`: neither the pump nor the Router (kilobytes: one slot machine per slot) is a
    /// value on any stack on the way, where `with_router` takes the Router by value and the pump
    /// is returned by value. What a task that keeps its pump in its own future builds it with
    /// (`spawn_session_with_router`).
    ///
    /// `make_router` writes the Router in the place it is handed and lends it back, which safe
    /// code does only by writing it there ([`MaybeUninit::write`]); one that lends back anything
    /// else has written no Router, and no pump is made: `None`, with what it was to be made
    /// of dropped. `place` is overwritten without dropping what it held.
    #[cfg(feature = "reassembly")]
    pub fn with_router_in(
        place: &mut MaybeUninit<Self>,
        runtime: CoopRuntime<C, D, K>,
        fields: PumpFields<C, L, D, K>,
        make_router: impl FnOnce(&mut MaybeUninit<R>) -> &mut R,
    ) -> Option<&mut Self> {
        let at = place.as_mut_ptr();
        let SessionDriveConfig {
            max_iters, role, ..
        } = fields.config;
        // SAFETY: `at` is `place`, valid for writes of a `Self`, and the record's field is lent as
        // the uninitialised place `MaybeUninit<LinkRecord<..>>` lays out as a `LinkRecord<..>`.
        let record = unsafe {
            &mut *core::ptr::addr_of_mut!((*at).record)
                .cast::<MaybeUninit<LinkRecord<C, L, D, R, K>>>()
        };
        let record = LinkRecord::with_router_in(record, fields, make_router)?;
        record.begin(role);
        let peer = record.session.actions().new_peer();
        // SAFETY: the record is written; the runtime, the cap and the peer are written here, each
        // once through its own address, so every field is.
        unsafe {
            core::ptr::addr_of_mut!((*at).runtime).write(runtime);
            core::ptr::addr_of_mut!((*at).cap).write(IterCap::new(max_iters));
            core::ptr::addr_of_mut!((*at).peer).write(peer);
            Some(place.assume_init_mut())
        }
    }

    /// What `Self::new` and [`Self::with_reassembly_arena`] share: the pump as a value, made by
    /// [`Self::build_in`] in a place of its own.
    #[inline(always)]
    fn build(
        runtime: CoopRuntime<C, D, K>,
        link: L,
        actions: SessionHandle<C, D, K>,
        entropy: EntropyOf<C, D, K>,
        config: SessionDriveConfig,
        reasm: R,
    ) -> Self {
        let mut place = MaybeUninit::<Self>::uninit();
        // SAFETY: the transport is written in the place it is handed: `MaybeUninit::write` lends
        // back the place it wrote, so `init_in` takes it as written. Then `build_in` has
        // written every field of the pump into `place`.
        unsafe {
            Self::build_in(
                &mut place,
                runtime,
                PumpFields {
                    link,
                    actions,
                    entropy,
                    config,
                },
                |transport, timeouts| {
                    let _ =
                        UnicastTransport::init_in(transport, timeouts, |slot| slot.write(reasm));
                },
            );
            place.assume_init()
        }
    }

    /// Build the pump IN `place`: its record ([`LinkRecord::build_in`], the transport by
    /// `write_transport`), then the runtime its loop runs on and the loop's iteration cap. No copy
    /// of the pump or of its machine is ever on the stack.
    ///
    /// # Safety
    /// `write_transport` leaves the transport written in the place it is handed, or finds it
    /// written.
    #[inline(always)]
    unsafe fn build_in(
        place: &mut MaybeUninit<Self>,
        runtime: CoopRuntime<C, D, K>,
        fields: PumpFields<C, L, D, K>,
        write_transport: impl FnOnce(&mut MaybeUninit<UnicastTransport<R>>, SessionTimeouts),
    ) {
        let at = place.as_mut_ptr();
        let SessionDriveConfig {
            max_iters, role, ..
        } = fields.config;
        // SAFETY: `at` is valid for writes of a `Self` (it is `place`), and each of its fields is
        // written once through its own address: the record by `LinkRecord::build_in`, under the
        // caller's word for `write_transport`.
        unsafe {
            LinkRecord::build_in(
                &mut *core::ptr::addr_of_mut!((*at).record)
                    .cast::<MaybeUninit<LinkRecord<C, L, D, R, K>>>(),
                fields,
                write_transport,
            );
            (*at).record.begin(role);
            let peer = (*at).record.session.actions().new_peer();
            core::ptr::addr_of_mut!((*at).runtime).write(runtime);
            core::ptr::addr_of_mut!((*at).cap).write(IterCap::new(max_iters));
            core::ptr::addr_of_mut!((*at).peer).write(peer);
        }
    }

    /// Borrow the runtime the pump's loop runs on. The synchronous driver uses it to take the
    /// executor pass that [`Self::step`] does not.
    pub fn runtime(&self) -> &CoopRuntime<C, D, K> {
        &self.runtime
    }

    /// The link the pump reads ([`LinkSession::link`]).
    pub fn link(&self) -> &L {
        self.record.link()
    }

    /// The session's receive ([`LinkRecord::receive`]).
    pub fn receive(&self) -> &UnicastRx<R> {
        self.record.receive()
    }

    /// Whether the last datagram's dispatch stopped at a reliable fragment that waits for a chain
    /// buffer ([`LinkRecord::waits_for_chain_buffer`]).
    pub fn waits_for_chain_buffer(&self) -> bool {
        self.record.waits_for_chain_buffer()
    }

    /// Advance the session by one iteration of the pump's loop (`LinkSession::step` with the
    /// record's transport, the loop's runtime and its cap). `Some(outcome)` means the session is
    /// finished (terminal FSM state, or the test iteration cap); `None` means call again.
    pub fn step<F>(&mut self, on_event: &mut F) -> Option<DriverOutcome>
    where
        F: EventSink,
    {
        let LinkRecord { session, transport } = &mut self.record;
        session.step(
            &self.runtime,
            &mut self.cap,
            transport,
            &self.peer,
            on_event,
        )
    }

    /// The session's bookkeeping at `now_ms`, with no input taken ([`LinkSession::service_due`]),
    /// counted against the loop's iteration cap.
    pub fn service_due<F: EventSink>(
        &mut self,
        now_ms: u64,
        on_event: &mut F,
    ) -> Option<DriverOutcome> {
        let LinkRecord { session, transport } = &mut self.record;
        session.serve_due(Some(&mut self.cap), transport, now_ms, on_event)
    }

    /// The first instant at which this session's bookkeeping falls due ([`LinkRecord::due_ms`]).
    pub fn due_ms(&mut self, now_ms: u64) -> Option<u64> {
        self.record.due_ms(now_ms)
    }

    /// The session's clock now, in the milliseconds its timers count ([`LinkSession::now_ms`]).
    pub fn now_ms(&self) -> u64 {
        self.record.now_ms()
    }

    /// Whether something was asked of the session from outside its loop
    /// ([`LinkSession::owes_out_of_band`]).
    pub fn owes_out_of_band(&self) -> bool {
        self.record.owes_out_of_band()
    }

    /// Whether a block-first message waits at the link for its room
    /// ([`LinkSession::firsts_wait`]).
    pub fn firsts_wait(&self) -> bool {
        self.record.firsts_wait()
    }

    /// Have the session's next step find due what a send kept out of its last
    /// ([`LinkSession::due_as_let_in`]).
    pub fn due_as_let_in(&self) {
        self.record.due_as_let_in();
    }

    /// Whether the session is established ([`LinkSession::is_established`]).
    pub fn is_established(&self) -> bool {
        self.record.is_established()
    }

    /// Whether the session's handshake completed ([`LinkSession::handshake_completed`]).
    pub fn handshake_completed(&self) -> bool {
        self.record.handshake_completed()
    }
}

impl<
        C: ClockSource,
        L: SessionDatagramLink,
        D: BoxedLinkDriver + ?Sized + 'static,
        R: RxReassembly,
        K: LockKind,
    > LinkRecord<C, L, D, R, K>
{
    /// The record of the link `fields` names, built in `place` and lent back: the transport with
    /// its Router made in its own field by `make_router`, then the session, so neither the record
    /// nor the Router is a value on any stack on the way. `make_router` writes the Router in the
    /// place it is handed and lends it back, which safe code does only by writing it there
    /// ([`MaybeUninit::write`]); one that lends back anything else has written no Router, and no
    /// record is made: `None`, with what it was to be made of dropped. `place` is overwritten
    /// without dropping what it held. The iteration cap of `fields` is a loop's, and not read, and
    /// its role is for [`Self::begin`], which its owner calls: the record built has said nothing.
    ///
    /// What a driver that holds the record in a row of its own and steps it itself makes it with
    /// ([`Self::service_due`], [`Self::take_input_now`]): it holds no runtime, and drops the
    /// record in its place once no step of it is under way.
    // Always inlined: what the record is made of is written in it from where the caller made it,
    // and lies whole in no frame on the way.
    #[cfg(feature = "reassembly")]
    #[inline(always)]
    pub fn with_router_in(
        place: &mut MaybeUninit<Self>,
        fields: PumpFields<C, L, D, K>,
        make_router: impl FnOnce(&mut MaybeUninit<R>) -> &mut R,
    ) -> Option<&mut Self> {
        let at = place.as_mut_ptr();
        // SAFETY: `at` is `place`, valid for writes of a `Self`, and the transport's field is lent
        // as the uninitialised place `MaybeUninit<UnicastTransport<R>>` lays out as a
        // `UnicastTransport<R>`.
        let transport = unsafe {
            &mut *core::ptr::addr_of_mut!((*at).transport)
                .cast::<MaybeUninit<UnicastTransport<R>>>()
        };
        UnicastTransport::init_in(transport, fields.config.timeouts, make_router)?;
        // SAFETY: the transport is written, and the session is written by `build_in`.
        unsafe {
            Self::build_in(place, fields, |_, _| {});
            Some(place.assume_init_mut())
        }
    }

    /// Build the record IN `place`: the transport by `write_transport` in its field, handed the
    /// handshake bounds of `fields` (one already written, which [`Self::with_router_in`] checked,
    /// is left as it is), so a transport whose Router could not be made is refused before any
    /// other part is taken; then the session in its own ([`LinkSession::init_in`]).
    ///
    /// # Safety
    /// `write_transport` leaves the transport written in the place it is handed, or finds it
    /// written.
    #[inline(always)]
    unsafe fn build_in(
        place: &mut MaybeUninit<Self>,
        fields: PumpFields<C, L, D, K>,
        write_transport: impl FnOnce(&mut MaybeUninit<UnicastTransport<R>>, SessionTimeouts),
    ) {
        let at = place.as_mut_ptr();
        // SAFETY: `at` is valid for writes of a `Self` (it is `place`), and each of its two fields
        // is lent once as the uninitialised place of its type: the transport is written by
        // `write_transport`, as the caller vouches, and the session by `LinkSession::init_in`.
        unsafe {
            write_transport(
                &mut *core::ptr::addr_of_mut!((*at).transport)
                    .cast::<MaybeUninit<UnicastTransport<R>>>(),
                fields.config.timeouts,
            );
            LinkSession::init_in(
                &mut *core::ptr::addr_of_mut!((*at).session)
                    .cast::<MaybeUninit<LinkSession<C, L, D, K>>>(),
                fields.link,
                fields.actions,
                fields.entropy,
            );
        }
    }

    /// Begin the link's session in `role` ([`LinkSession::begin`]).
    pub fn begin(&mut self, role: SessionRole) {
        self.session.begin(role);
    }

    /// The link the record reads ([`LinkSession::link`]).
    pub fn link(&self) -> &L {
        self.session.link()
    }

    /// The session's receive: what a build that counts the paths of the units it read reads them
    /// off (`UnicastRx::path_counts`, the session core's `rx-path-counts`).
    pub fn receive(&self) -> &UnicastRx<R> {
        self.transport.rx()
    }

    /// Whether the last datagram's dispatch stopped at a reliable fragment that waits for a chain
    /// buffer (`UnicastRx::waits_for_chain_buffer`): the link keeps it, to be read again once
    /// the session's pool gives a buffer back.
    pub fn waits_for_chain_buffer(&self) -> bool {
        self.transport.rx().waits_for_chain_buffer()
    }

    /// The session's bookkeeping at `now_ms`, with no input taken ([`LinkSession::service_due`]
    /// with the record's transport).
    pub fn service_due<F: EventSink>(
        &mut self,
        now_ms: u64,
        on_event: &mut F,
    ) -> Option<DriverOutcome> {
        self.session
            .service_due(&mut self.transport, now_ms, on_event)
    }

    /// The next unit of the link's input handed to the session at `now_ms`
    /// ([`LinkSession::take_input_now`]).
    pub fn take_input_now<F: EventSink>(
        &mut self,
        peer: &PeerCommon<K::Word>,
        now_ms: u64,
        on: bool,
        rest: &mut TakeRest,
        on_event: &mut F,
    ) -> TakeEnd {
        self.session
            .take_input_now(&mut self.transport, peer, now_ms, on, rest, on_event)
    }

    /// Whether the walk whose takes left `rest` leaves the link holding input its next one reads
    /// with no wait, the unit they left let go of ([`FaceRx::over`]): none while the last dispatch
    /// waits for a chain buffer ([`Self::waits_for_chain_buffer`]).
    pub fn over(&mut self, rest: &mut TakeRest) -> bool {
        self.session.over(&mut self.transport, rest) && !self.waits_for_chain_buffer()
    }

    /// Whether the walk of a take that left a record in `unit` ([`TakeEnd::Record`]), handed since, is
    /// over with it, as its next take would find: `Ok` with whether the link holds input the next walk
    /// reads with no wait, its own end among it ([`Self::over`]), and `Err` with what the walk that goes on takes, the rest of
    /// the unit or the next one, which the link was asked for as a take of the reader `by` asks it.
    pub fn ends_with(&mut self, unit: HeldUnit, by: WalkedBy) -> Result<bool, TakeRest> {
        let more = self.session.ends_with(&mut self.transport, unit, by)?;
        Ok(more && !self.waits_for_chain_buffer())
    }

    /// The first instant at which this session's bookkeeping falls due ([`LinkSession::due_ms`]).
    pub fn due_ms(&mut self, now_ms: u64) -> Option<u64> {
        self.session.due_ms(&mut self.transport, now_ms)
    }

    /// The session's clock now, in the milliseconds its timers count ([`LinkSession::now_ms`]).
    pub fn now_ms(&self) -> u64 {
        self.session.now_ms()
    }

    /// Whether something was asked of the session from outside its loop
    /// ([`LinkSession::owes_out_of_band`]).
    pub fn owes_out_of_band(&self) -> bool {
        self.session.owes_out_of_band()
    }

    /// Whether the lease of the link's peer ended by `now_ms` ([`LinkSession::lease_came`]).
    pub fn lease_came(&self, now_ms: u64) -> bool {
        self.session.lease_came(now_ms)
    }

    /// Keep the lease from ending a link whose input waits unread ([`LinkSession::hear_unread`]).
    pub fn hear_unread(&self, now_ms: u64) {
        self.session.hear_unread(now_ms, false);
    }

    /// Keep the lease from ending a link whose input lies read ahead and not taken yet
    /// ([`LinkSession::hear_unread`]).
    #[cfg(wz_link_owes)]
    pub fn hear_kept(&self, now_ms: u64) {
        self.session.hear_unread(now_ms, true);
    }

    /// Keep the lease from ending a link no input is taken of while its peer's bytes move
    /// ([`LinkSession::hear_counted`]).
    #[cfg(wz_link_owes)]
    pub fn hear_counted(&self, now_ms: u64, moved: impl FnOnce(u32) -> bool) {
        self.session.hear_counted(now_ms, moved);
    }

    /// Whether a block-first message waits at the link for its room
    /// ([`LinkSession::firsts_wait`]).
    pub fn firsts_wait(&self) -> bool {
        self.session.firsts_wait()
    }

    /// Have the session's next step find due what a send kept out of its last
    /// ([`LinkSession::due_as_let_in`]).
    pub fn due_as_let_in(&self) {
        self.session.due_as_let_in();
    }

    /// Whether the session is established ([`LinkSession::is_established`]).
    pub fn is_established(&self) -> bool {
        self.session.is_established()
    }

    /// Whether the session's handshake completed ([`LinkSession::handshake_completed`]).
    pub fn handshake_completed(&self) -> bool {
        self.session.handshake_completed()
    }
}

impl<
        C: ClockSource,
        L: SessionDatagramLink,
        D: BoxedLinkDriver + ?Sized + 'static,
        K: LockKind,
    > LinkSession<C, L, D, K>
{
    /// Build the session IN `place` and lend it: the engine is made in its field and
    /// initialised there, and every other field is written where it lies, so no copy of the
    /// session or of its machine is ever on the stack. `place` is overwritten without dropping
    /// what it held. It is handed the session's own parts alone: the handshake bounds of a pump's
    /// config are the transport's, which its owner built with them, its iteration cap a loop's, and
    /// its role is for [`Self::begin`]: the session built has said nothing.
    ///
    /// Never inlined, for the stack: the engine's initial transition runs in here, and what
    /// the machine calls beneath is on the stack for as long as it runs.
    #[inline(never)]
    pub fn init_in(
        place: &mut MaybeUninit<Self>,
        link: L,
        actions: SessionHandle<C, D, K>,
        entropy: EntropyOf<C, D, K>,
    ) -> &mut Self {
        let at = place.as_mut_ptr();
        // SAFETY: `at` is valid for writes of a `Self` (it is `place`), each field is written
        // exactly once below through its own address, and the engine is used only after its
        // field is written; then every field is written and the session is whole.
        unsafe {
            // The engine is made in its field (`MaybeUninit<T>` has the layout of `T`).
            let engine = new_session_engine_in(
                &mut *core::ptr::addr_of_mut!((*at).engine)
                    .cast::<MaybeUninit<SessionEngine<CoopRuntime<C, D, K>, CoopTime<C>>>>(),
                actions,
                entropy,
            );
            // `new_session_engine_in` yields an un-initialized engine (the AP
            // convention — the caller runs the SCXML initial transition into the
            // `Init` state). Without this the role's activation lands on
            // an engine that never entered `Init`, so `inbound.start` /
            // `outbound.start` does not transition into `AwaitingInitSyn` /
            // `LinkOpening` and the whole handshake stalls.
            engine.initialize().unwrap_or_else(|never| match never {});

            // Read while the link is still here to ask: a link is made once its stream's
            // handshake is done, so one that ends at a date knows it by now.
            #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
            core::ptr::addr_of_mut!((*at).expiry_look_ms).write(link.expiry_left_ms().map(|_| 0));
            core::ptr::addr_of_mut!((*at).link).write(link);
            #[cfg(feature = "session-slot")]
            core::ptr::addr_of_mut!((*at).pending_role).write(None);
            place.assume_init_mut()
        }
    }

    /// Begin the session in `role`: an acceptor waits for its peer's InitSyn, and an initiator
    /// sends its own, over a link not yet made (`dtls`) once the link says it is. Apart from the
    /// session's making, so that what a link is built from has left the stack before the frame is
    /// sent, the deepest call of an open. Under `session-slot` the first step begins it
    /// (`pending_role`).
    #[inline(always)]
    pub fn begin(&mut self, role: SessionRole) {
        #[cfg(feature = "session-slot")]
        {
            self.pending_role = Some(role);
        }
        #[cfg(not(feature = "session-slot"))]
        self.activate(role, &mut wz_session_core::driver_loop::Unread);
    }

    /// Hand the machine what starts `role` in it.
    #[inline(never)]
    fn activate(&mut self, role: SessionRole, on_event: &mut dyn EventSink) {
        for event in role.activation() {
            wz_session_core::drive::step_session(&mut self.engine, *event, on_event);
        }
        #[cfg(feature = "dtls")]
        leave_link_opening(&mut self.engine, &self.link, on_event);
    }

    /// The link the session reads: what its owner reads the link's own facts off (its held
    /// input, what it owes its stack) after a step, with no other handle on it.
    pub fn link(&self) -> &L {
        &self.link
    }

    /// The link's actions, as the machine's binding holds them.
    #[inline(always)]
    fn actions(&self) -> &SessionHandle<C, D, K> {
        self.engine.actions().actions_handle()
    }

    /// Advance the session by one iteration of a pump's loop over `transport`, on `runtime`, whose
    /// next timer bounds the link's wait, and counted against `cap`. `Some(outcome)` means the
    /// session is finished (terminal FSM state, or the test iteration cap); `None` means call
    /// again.
    ///
    /// Deliberately does NOT pump the runtime. Who drives the executor is
    /// the DRIVER's question and the two drivers answer it differently:
    /// `run_session` owns its loop and so takes the pass itself, while
    /// `session_task` runs INSIDE the executor — pumping from there would
    /// have the session drive the pool that is currently polling it, which
    /// is precisely the inversion `CoopLocalSet` exists to remove.
    ///
    /// One iteration is the session's opening (the role's deferred activation, the end of a
    /// finished session, a request from outside the loop, the link's own service), then the walk
    /// of the session's receive that every read of a face walks ([`FaceRead::walk`]): the units
    /// the link holds, each handed before the next is read, and the session's bookkeeping at its
    /// time ([`UnicastTransport::on_time`]) after the first of them, or with none where the link
    /// held none. The opening comes first, so no unit is read before the role is active. The
    /// application layer's wake and the sweep of the fragment chains are part of that bookkeeping,
    /// so they come after the first unit and not before it: one order for every walk of a face's
    /// read, which judges the lease after what the peer sent last. A session that ends in the
    /// walk is found final by the next step.
    fn step<R: RxReassembly, F: EventSink>(
        &mut self,
        runtime: &CoopRuntime<C, D, K>,
        cap: &mut IterCap,
        transport: &mut UnicastTransport<R>,
        peer: &PeerCommon<K::Word>,
        on_event: &mut F,
    ) -> Option<DriverOutcome> {
        match self.open_step(Some(cap), on_event) {
            Opened::Ended(outcome) => return Some(outcome),
            Opened::Raised => return None,
            Opened::Ready => {}
        }
        #[cfg(all(wz_requests_stay, wz_link_owes))]
        let stopped = transport.rx().resumes_datagram();
        #[cfg(not(all(wz_requests_stay, wz_link_owes)))]
        let stopped = false;
        if stopped {
            self.wait_for_room();
        } else {
            self.wait_in_link(runtime, transport);
        }
        self.actions().offer_kept_under(on_event);
        // A Router lent to the receive only for its session's step (`RxReassembly::ready`): outside
        // the lend the step walks nothing, and the link keeps its input for a step that can stage
        // it.
        if !transport.ready() {
            return None;
        }
        let now_ms = self.actions().clock.now_monotonic_ms();
        FaceRead::over(PumpRx {
            session: self,
            transport,
            peer,
            rest: TakeRest::default(),
        })
        .walk(ReadInput::Due, now_ms, on_event);
        None
    }

    /// The session's bookkeeping at `now_ms`, with no input taken: the role's deferred
    /// activation, the end of a finished session, what was asked of it from outside the loop, the
    /// link's own service, and the time handed to `transport` (the application layer's wake, the
    /// reassembly sweep and the timers, [`UnicastTransport::on_time`]). What a driver that holds
    /// the pump itself calls when something of the session is due ([`Self::due_ms`],
    /// [`Self::owes_out_of_band`]) and not at every unit of input. That driver does the waiting,
    /// so the link is told to wait for nothing. `Some(outcome)` once the session is finished.
    pub fn service_due<R: RxReassembly, F: EventSink>(
        &mut self,
        transport: &mut UnicastTransport<R>,
        now_ms: u64,
        on_event: &mut F,
    ) -> Option<DriverOutcome> {
        self.serve_due(None, transport, now_ms, on_event)
    }

    /// [`Self::service_due`], counted against a pump's iteration cap where `cap` is one.
    #[inline(always)]
    fn serve_due<R: RxReassembly, F: EventSink>(
        &mut self,
        cap: Option<&mut IterCap>,
        transport: &mut UnicastTransport<R>,
        now_ms: u64,
        on_event: &mut F,
    ) -> Option<DriverOutcome> {
        match self.open_step(cap, on_event) {
            Opened::Ended(outcome) => return Some(outcome),
            Opened::Raised => return None,
            Opened::Ready => {}
        }
        self.link.service_within(0);
        self.actions().offer_kept_under(on_event);
        // A session told its link is lost is handed no time in the same turn: the next service
        // finds it finished.
        #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
        if self.lose_expired(transport, now_ms, on_event) {
            return None;
        }
        let actions = self.actions().clone();
        transport.on_time(&mut self.engine, &actions, now_ms, on_event);
        None
    }

    /// The next unit of the link's input handed to the session at `now_ms` through `transport`, with
    /// none of the bookkeeping of [`Self::service_due`] ([`UnicastTransport::input_at`]): read where
    /// the link holds it and its records dispatched one at a time, each outcome reported as it
    /// happens. `rest` holds it past the take, until the walk's next one or its end
    /// (`Self::over`) lets go of it, so the link is told of a unit and asked for the next at once
    /// ([`SessionDatagramLink::unit_after`]); one found behind another is taken only where the sink
    /// reads on to it ([`EventSink::reads_on`]), and while the clock stands at `now_ms`: the walk's
    /// reader has the time of its other links and of its session to keep, and the callbacks of one unit
    /// may run for long, so what is left is the next walk's, which begins with no wait. Of the unit
    /// left so the ends at its front are handed all the same, where the sink takes them past its read
    /// ([`EventSink::takes_ends`]), and the walk takes no other. A record the
    /// sink is left to hand
    /// ([`EventSink::ask_place`]) ends the take in its unit ([`TakeEnd::Record`]), and the next take reads
    /// on from there. `on` where the walk handed a unit before, whichever let go of it: what is read
    /// behind one is read at an instant of its own, and the sink told so
    /// ([`EventSink::goes_on`]). None is taken while the Router is not lent to the receive, when the
    /// link holds nothing, or when the link is gone, which the session is then told, after everything
    /// queued before the end was read.
    // What the observer does runs on this frame and the dispatch's: a Push record arrives as
    // `IterationEvent::InPlace`, lent where the unit lies, and a Fragment is staged into its slot
    // from there.
    pub fn take_input_now<R: RxReassembly, F: EventSink>(
        &mut self,
        transport: &mut UnicastTransport<R>,
        peer: &PeerCommon<K::Word>,
        now_ms: u64,
        on: bool,
        rest: &mut TakeRest,
        on_event: &mut F,
    ) -> TakeEnd {
        let actions = &self.actions().clone();
        let mut turn = transport.input_at(now_ms);
        // The unit to read, the clock where it lies behind something handed, and whether the walk reads
        // no further than the ends at its front.
        let (unit, behind, over) = match rest.unit.take() {
            // Given behind the last one as a record in that was handed (`Self::ends_with`), and the
            // sink asked whether it reads on, by the walk.
            Some(unit) if rest.unread && turn.ready() => {
                rest.unread = false;
                (
                    unit,
                    Some(actions.clock.now_monotonic_ms()),
                    on_event.ends_alone(),
                )
            }
            Some(unit) => {
                // Handed since and the sink asked whether it reads on, by the walk.
                let left = core::mem::take(&mut rest.record);
                let (short, ready) = (Self::is_short(&mut turn, unit), turn.ready());
                if short && left && ready {
                    (
                        unit,
                        Some(actions.clock.now_monotonic_ms()),
                        on_event.ends_alone(),
                    )
                } else if short || !ready || rest.last {
                    // Let go of at the walk's end, as short as it is.
                    core::hint::cold_path();
                    rest.unit = Some(unit);
                    return TakeEnd::Nothing;
                } else {
                    match self.link.unit_after(unit, rest.by) {
                        // Asked of a unit the link found and not after the one before it: most walks
                        // find one unit, and those ask nothing.
                        Ok(next) => {
                            let read_ms = actions.clock.now_monotonic_ms();
                            let reads_on = if left {
                                !on_event.ends_alone()
                            } else {
                                on_event.reads_on()
                            };
                            (next, Some(read_ms), read_ms > now_ms || !reads_on)
                        }
                        Err(more) => {
                            rest.more = Some(more);
                            return TakeEnd::Nothing;
                        }
                    }
                }
            }
            None if !turn.ready() => return TakeEnd::Nothing,
            // A walk that served the session's time let go of its unit, and the buffer with it.
            None if on && rest.by.leaves_buffer() => {
                core::hint::cold_path();
                return TakeEnd::Nothing;
            }
            None => {
                let Some(unit) = self.link.next_unit() else {
                    core::hint::cold_path();
                    if let Some(cause) = self.link.lost() {
                        turn.lose(&mut self.engine, cause, on_event);
                    } else if self.link.part_came() {
                        // Before the stamp, which the part is read by.
                        #[cfg(feature = "hears-parts")]
                        if on_event.hears_parts() {
                            match self.link.held_part() {
                                // SAFETY: the link stands, and receives nothing before this returns.
                                Some(part) => {
                                    turn.hear_part(unsafe { part.bytes() }, actions, on_event);
                                }
                                None => on_event
                                    .event(wz_session_core::driver_loop::IterationEvent::PartComes),
                            }
                        }
                        // At an instant of its own: a callback may have run since the walk's.
                        ReadClock.stamp(actions);
                    }
                    return TakeEnd::Nothing;
                };
                // A walk that served the session's time let go of the unit it took before.
                (
                    unit,
                    on.then(|| actions.clock.now_monotonic_ms()),
                    on && on_event.ends_alone(),
                )
            }
        };
        if over {
            core::hint::cold_path();
            // SAFETY: as of the unit read below.
            let bytes = unsafe { unit.bytes() };
            if !(on_event.takes_ends() && turn.ends_ahead(bytes, actions)) {
                (rest.unit, rest.unread) = (Some(unit), true);
                return TakeEnd::Nothing;
            }
            rest.last = true;
        }
        // What is read behind a record or a unit handed already is read at an instant of its own,
        // as the callbacks of what was handed may have run for long: a receipt stamped at the walk's
        // would be older than the peer's silence, and the next walk would end its link by it.
        if let Some(now_ms) = behind {
            turn.read_at(now_ms);
            on_event.goes_on(Some(now_ms));
        }
        // SAFETY: the link is this session's, and is told the unit is over once its records are
        // handed, by the next take or `Self::over`.
        let bytes = unsafe { unit.bytes() };
        // The link keeps the unit where it lies for as long as its session holds it, so whether
        // another record is taken is the session's sink's alone to say.
        let datagram = wz_session_core::drive::LentDatagram::bytes(bytes).kept_by_link(true);
        turn.datagram(datagram, &mut self.engine, actions, peer, &mut *on_event);
        // The unit that established the lean transport is the last one of the universal framing: the
        // link reads the front of the next one once this one is over.
        #[cfg(feature = "transport-lowlatency")]
        if actions.is_lowlatency() && actions.is_established() {
            self.link.lean_framing();
        }
        rest.unit = Some(unit);
        // The record the dispatch stopped at for the sink to hand: the take ends, so the program is
        // called on none of its frames.
        if on_event.ask_place().is_some_and(|place| place.holds()) {
            rest.record = true;
            return TakeEnd::Record;
        }
        // Read off the machine, as the dispatch of the unit reads it, so a unit that moved it is
        // known wherever in it the message that did lay.
        if wz_session_core::link_step::LinkStep::of(self.engine.get_current_state())
            == wz_session_core::link_step::LinkStep::Open
        {
            TakeEnd::Unit
        } else {
            core::hint::cold_path();
            TakeEnd::Last
        }
    }

    /// Let go of the unit `rest` holds of the last take, and whether the link holds input the next
    /// walk reads with no wait ([`SessionDatagramLink::holds_input`]): as the link said when it was
    /// told of a unit last, and asked here where the walk told it of none.
    fn over<R: RxReassembly>(
        &self,
        transport: &mut UnicastTransport<R>,
        rest: &mut TakeRest,
    ) -> bool {
        let more = rest.more.take();
        let Some(unit) = rest.unit.take() else {
            return more.unwrap_or_else(|| self.link.holds_input());
        };
        (rest.record, rest.last) = (false, false);
        // The turn's instant is a dispatch's alone, and none is made.
        let short =
            core::mem::take(&mut rest.unread) || Self::is_short(&mut transport.input_at(0), unit);
        self.link.unit_over(unit, AfterUnit::kept(short))
    }

    /// Let go of `unit`, read to its end, for the next one, as the take after it would
    /// ([`Self::take_input_now`]): `Err` with what a walk goes on by, and `Ok` with whether the link
    /// holds input yet where it has no unit to give, to the reader `by`.
    fn ends_with<R: RxReassembly>(
        &self,
        transport: &mut UnicastTransport<R>,
        unit: HeldUnit,
        by: WalkedBy,
    ) -> Result<bool, TakeRest> {
        // The turn's instant is a dispatch's alone, and none is made.
        let mut turn = transport.input_at(0);
        if Self::is_short(&mut turn, unit) || !turn.ready() {
            return Err(TakeRest::of(Some(unit), false, by));
        }
        match self.link.unit_after(unit, by) {
            Ok(next) => Err(TakeRest::of(Some(next), true, by)),
            Err(more) => Ok(more),
        }
    }

    /// Whether the dispatch of `unit` stopped short of its end, to be read on from there.
    #[inline(always)]
    fn is_short<R: RxReassembly>(turn: &mut InputTurn<'_, R>, unit: HeldUnit) -> bool {
        // SAFETY: as in `Self::take_input_now`: the unit is not over yet.
        cfg!(any(feature = "alloc", wz_requests_stay))
            && turn.resumes_datagram()
            && !turn.ends_datagram(unsafe { unit.bytes() }.len())
    }

    /// The first instant, in the session's monotonic milliseconds, at which this session's
    /// bookkeeping falls due ([`Self::service_due`]): its link's due as `transport`'s timers hold
    /// it, the application layer's wake with the transport's deadlines, read here where it is to
    /// be read anew ([`UnicastTransport::due_ms`]). A timer of the runtime is none of it: no
    /// service of the session fires one. A Router the transport is lent keeps the deadline of its
    /// chains with its owner, which sweeps it. `None` when nothing is armed. A session whose
    /// machine finished is due at once: the service that ends it is all it owes
    /// ([`Self::service_due`]), and a step that finished it by what it took serves nothing.
    // Out of line: a link's look asks it before the walk and the walk again after.
    #[inline(never)]
    pub fn due_ms<R>(&mut self, transport: &mut UnicastTransport<R>, now_ms: u64) -> Option<u64> {
        if self.engine.is_in_final_state() {
            return Some(now_ms);
        }
        let actions = self.actions().clone();
        let due_ms = transport.due_ms(&mut self.engine, &actions, now_ms);
        #[cfg(feature = "dtls")]
        let due_ms = self.opening_due_ms(now_ms, due_ms);
        // The link's expiry is the session's deadline too, though no timer of its transport's.
        #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
        if let Some(expiry_ms) = self.expiry_due_ms(now_ms) {
            return Some(due_ms.map_or(expiry_ms, |due_ms| due_ms.min(expiry_ms)));
        }
        due_ms
    }

    /// `due_ms`, or sooner while the session waits for its link to be made and the link's own
    /// layer keeps a timer (a DTLS dial sends its flight again when it falls due), which no input
    /// wakes the session for.
    #[cfg(feature = "dtls")]
    fn opening_due_ms(&self, now_ms: u64, due_ms: Option<u64>) -> Option<u64> {
        if self.engine.get_current_state() != SessionFsmUnicastState::LinkOpening {
            return due_ms;
        }
        let Some(left_ms) = self.link.step_due_ms() else {
            return due_ms;
        };
        let at_ms = now_ms.saturating_add(left_ms);
        Some(due_ms.map_or(at_ms, |due_ms| due_ms.min(at_ms)))
    }

    /// When, on the session's clock, the link is next to be asked how long is left before its
    /// peer's expiry, which is when it expires once that is nearer than
    /// [`EXPIRY_LOOK_MAX_MS`]: `None` for a link that ends at no date. The link is asked here
    /// once the last answer has run out, and an answer of 0, the chain expired, is due at
    /// `now_ms`. A link that no longer says how long is left ends at no date from then on.
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn expiry_due_ms(&mut self, now_ms: u64) -> Option<u64> {
        let look_ms = self.expiry_look_ms?;
        if now_ms < look_ms {
            return Some(look_ms);
        }
        self.expiry_look_ms = self
            .link
            .expiry_left_ms()
            .map(|left_ms| now_ms.saturating_add(left_ms.min(EXPIRY_LOOK_MAX_MS)));
        self.expiry_look_ms
    }

    /// End the link when the chain its peer presented has expired at `now_ms`: the session is
    /// told its link is lost ([`LostCause::CertificateExpired`]) and `on_event` the outcome, with
    /// no Close sent, as upstream zenoh closes the link alone
    /// (`io/zenoh-link-commons/src/tls.rs` @ `return link.expire().await;`). Whether it was
    /// ended: once, as the link is asked for no date after it.
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    fn lose_expired<R: RxReassembly, F: EventSink>(
        &mut self,
        transport: &mut UnicastTransport<R>,
        now_ms: u64,
        on_event: &mut F,
    ) -> bool {
        let expired = self
            .expiry_due_ms(now_ms)
            .is_some_and(|due_ms| due_ms <= now_ms);
        if expired {
            self.expiry_look_ms = None;
            transport.input_at(now_ms).lose(
                &mut self.engine,
                LostCause::CertificateExpired,
                on_event,
            );
        }
        expired
    }

    /// The session's clock now, in the milliseconds its timers count: the reading a step of the
    /// session takes (`Self::step`).
    pub fn now_ms(&self) -> u64 {
        self.actions().clock.now_monotonic_ms()
    }

    /// Whether something was asked of the session from outside its loop (a close, an exhausted
    /// congestion wait, the transport deleted on another link) that [`Self::service_due`]
    /// raises. Read only: the request stays for the service to take.
    pub fn owes_out_of_band(&self) -> bool {
        self.actions().out_of_band_owed()
    }

    /// Whether the lease of the link's peer ended by `now_ms`, as nothing read of the link since says
    /// ([`wz_session_core::drive::lease_wake_deadline`]): asked of a link whose driver holds its input
    /// back, it is the bound of that hold.
    #[cold]
    #[inline(never)]
    pub fn lease_came(&self, now_ms: u64) -> bool {
        wz_session_core::drive::lease_wake_deadline(self.actions())
            .is_some_and(|due_ms| now_ms >= due_ms)
    }

    /// Count the peer heard at `now_ms` where its lease ends by then with input of the link unread
    /// at this node: a unit the link hands and keeps. A link that could not read what may wait
    /// ([`SessionDatagramLink::may_hold_unread`]) says neither that its peer spoke nor that it was
    /// silent, so its lease is put off to a next look ([`wz_session_core::drive::put_off_lease`]) and
    /// judged once it could read. What a driver calls before it hands the session its
    /// time with none of its input, so the lease judged in it is the peer's silence and not the
    /// driver's. No unit of the link is out when it is called.
    ///
    /// `kept`: a store of the link's session holds input of the link read ahead (`InputStore`), so
    /// nothing is asked of the link.
    // Out of line and cold: a link is asked only where its lease ends.
    #[cold]
    #[inline(never)]
    pub fn hear_unread(&self, now_ms: u64, kept: bool) {
        wz_session_core::drive::hear_unread(self.actions(), now_ms, || {
            if kept {
                return true;
            }
            if let Some(unit) = self.link.next_unit() {
                self.link.unit_over(unit, AfterUnit::Keep);
                return true;
            }
            self.link.part_came()
        });
        // Past the stamp of a peer heard above the lease has time left, and the link is not asked.
        #[cfg(feature = "session-unicast-accept")]
        wz_session_core::drive::put_off_lease(self.actions(), now_ms, || {
            self.link.may_hold_unread()
        });
    }

    /// Count the peer heard at `now_ms` where its lease ends by then and `moved` finds that the count
    /// it is handed, of the bytes that came from the peer and those it acknowledged
    /// ([`SessionDatagramLink::peer_counts`]), is not the one it was handed last: what a driver whose
    /// read of the link stands still calls before it hands the session its time. That input waits
    /// unread ([`Self::hear_unread`]) says nothing there, as a peer that stopped leaves some for good.
    /// A stack that cannot tell leaves the link to its lease.
    // Out of line and cold, as `Self::hear_unread` is.
    #[cfg(wz_link_owes)]
    #[cold]
    #[inline(never)]
    pub fn hear_counted(&self, now_ms: u64, moved: impl FnOnce(u32) -> bool) {
        wz_session_core::drive::hear_unread(self.actions(), now_ms, || {
            let counts = SessionDatagramLink::peer_counts(&self.link);
            counts.is_some_and(|counts| moved(counts.acked.wrapping_add(counts.came)))
        });
    }

    /// Whether a block-first message waits at the link for its room, which a due step of the
    /// session offers it ([`wz_session_core::session_actions::SessionLinkActions::firsts_wait`]).
    #[inline]
    pub fn firsts_wait(&self) -> bool {
        self.actions().firsts_wait()
    }

    /// Have the session's next step find due what a send kept out of its last, that send having let
    /// the link go ([`wz_session_core::session_actions::SessionLinkActions::due_as_let_in`]).
    pub fn due_as_let_in(&self) {
        self.actions().due_as_let_in();
    }

    /// Whether the session is established, its handshake over and not yet closed: read off its
    /// actions, the one record of it.
    pub fn is_established(&self) -> bool {
        self.actions().is_established()
    }

    /// Whether the session's handshake completed, the session ended since or not: read off its
    /// actions, as [`Self::is_established`] is.
    pub fn handshake_completed(&self) -> bool {
        self.actions().handshake_completed()
    }

    /// The part of an iteration before the clock is read: the role's deferred activation, the end
    /// of a finished session or of a pump's iteration cap `cap`, and a request from outside the
    /// loop, which ends the iteration once raised. The link's own service is the caller's after it
    /// ([`Self::step`], [`Self::service_due`]), which knows whether the link is what waits, and so
    /// is the offer of a kept batch: the service may have written the frame that stood in front of
    /// a batch a conduit keeps for want of the link's room to begin it.
    /// Each step of the machine here may write on the link, so it is made under `on_event`'s hold of
    /// the link's sends ([`EventSink::sends`]), taken only where there is a step to make.
    fn open_step(&mut self, cap: Option<&mut IterCap>, on_event: &mut dyn EventSink) -> Opened {
        // The role's activation, deferred from the pump's making (`session-slot`).
        #[cfg(feature = "session-slot")]
        if let Some(role) = self.pending_role.take() {
            self.activate(role, on_event);
        }
        #[cfg(feature = "dtls")]
        leave_link_opening(&mut self.engine, &self.link, on_event);
        if self.engine.is_in_final_state() {
            return Opened::Ended(DriverOutcome::Terminated);
        }
        if cap.is_some_and(IterCap::spent) {
            return Opened::Ended(DriverOutcome::IterationLimit);
        }

        // R2922 — raise what the session was asked from OUTSIDE the loop (a
        // rail close) before servicing the link. This loop polls every
        // iteration, so it needs no wake of its own.
        if self.owes_out_of_band() {
            let actions = self.actions().clone();
            if wz_session_core::drive::check_out_of_band(&actions, &mut self.engine, on_event) {
                return Opened::Raised;
            }
        }
        Opened::Ready
    }

    /// The link's service while its session leaves a query unread for want of room to answer it
    /// ([`SessionDatagramLink::serve_for_room`]). Its lease is kept by the bytes that move and not by
    /// the input that waits, which may be a stopped peer's last, so two nodes that each wait for the
    /// other's room end their link as one of them stopping does.
    #[cold]
    #[inline(never)]
    fn wait_for_room(&self) {
        #[cfg(all(wz_requests_stay, wz_link_owes))]
        {
            if self.link.serve_for_room() {
                wz_session_core::drive::hear_moved(self.actions());
            }
        }
    }

    /// The link's service of a loop that waits in its link ([`Self::step`]): for a link that
    /// makes use of it, bounded by how long nothing is due, the session's due and the next timer
    /// of the runtime, whose pass waits for this one, to the microsecond; `u64::MAX` where
    /// neither stands.
    fn wait_in_link<R>(
        &mut self,
        runtime: &CoopRuntime<C, D, K>,
        transport: &mut UnicastTransport<R>,
    ) {
        if !self.link.uses_wake_budget() {
            self.link.service();
            return;
        }
        let now_us = self.actions().clock.now_monotonic_us();
        let session_us = self
            .due_ms(transport, now_us / 1000)
            .map_or(u64::MAX, |due_ms| {
                due_ms.saturating_mul(1000).saturating_sub(now_us)
            });
        let runtime_us = runtime.time_to_next_timer_us().unwrap_or(u64::MAX);
        self.link.service_within(session_us.min(runtime_us));
    }
}

/// The receive of a pump's session as the walk of a face's read drives it ([`LinkSession::step`]):
/// the session and the transport it is stepped with, its opening already made by the step that
/// walks it, so the bookkeeping the walk serves is the time handed to the transport and nothing
/// of the opening.
struct PumpRx<
    'p,
    C: ClockSource,
    L: SessionDatagramLink,
    D: BoxedLinkDriver + ?Sized + 'static,
    K: LockKind,
    R,
> {
    session: &'p mut LinkSession<C, L, D, K>,
    transport: &'p mut UnicastTransport<R>,
    peer: &'p PeerCommon<K::Word>,
    rest: TakeRest,
}

impl<
        C: ClockSource,
        L: SessionDatagramLink,
        D: BoxedLinkDriver + ?Sized + 'static,
        K: LockKind,
        R: RxReassembly,
    > FaceRx for PumpRx<'_, C, L, D, K, R>
{
    fn take<F: EventSink>(&mut self, now_ms: u64, on: bool, sink: &mut F) -> TakeEnd {
        self.session
            .take_input_now(self.transport, self.peer, now_ms, on, &mut self.rest, sink)
    }

    fn runs<F: EventSink>(&mut self, begun: bool, sink: &mut F) {
        sink.takes_units(begun);
    }

    fn over(&mut self) -> bool {
        self.session.over(self.transport, &mut self.rest)
            && !self.transport.rx().waits_for_chain_buffer()
    }

    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        // Judged before the time is handed, as the opening judges it: a session told its link is
        // lost, or that read its peer's close, is handed no time.
        if self.session.engine.is_in_final_state() {
            return true;
        }
        #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
        if self.session.lose_expired(self.transport, now_ms, sink) {
            return true;
        }
        let actions = self.session.actions().clone();
        self.transport
            .on_time(&mut self.session.engine, &actions, now_ms, sink);
        false
    }

    fn established(&self) -> bool {
        self.session.handshake_completed()
    }

    fn stands(&self) -> bool {
        self.session.is_established()
    }
}

/// How the part of a pump's iteration before its clock reading ended ([`LinkSession::step`]).
enum Opened {
    /// The session is finished.
    Ended(DriverOutcome),
    /// A request from outside the loop was raised, which ends the iteration.
    Raised,
    /// The iteration goes on.
    Ready,
}

/// The MCU session AS A TASK — the `!Send` future that
/// `CoopLocalSet::spawn_local` hosts.
///
/// R2364. This is the MCU answer to what `TokioRuntime::spawn` gives the AP
/// profile: the MCU action bundle is `Rc`-backed and `!Send` on purpose (that
/// `Rc` is what reaches ARMv6-M, where `alloc::sync::Arc` does not exist), so
/// the session runs IN the local set rather than as a caller-owned loop.
///
/// Awaits [`yield_now`] between iterations rather than spinning, so every
/// other task in the pool — and the local set's own runtime pass — gets a
/// turn each time round. The returned value is the same [`DriverOutcome`]
/// `run_session` returns; reach it through the `CoopLocalJoinHandle` the
/// spawn of it hands back. Its caller keeps what owns the link for as long as the task runs; a
/// session whose task owns its link is `crate::owned_session::spawn_owned_session`'s.
#[cfg(not(all(feature = "session-slot", feature = "reassembly")))]
pub async fn session_task<C, L, F>(
    runtime: CoopRuntime<C>,
    link: L,
    actions: SessionHandle<C>,
    entropy: SessionEntropy,
    config: SessionDriveConfig,
    mut on_event: F,
) -> DriverOutcome
where
    C: ClockSource,
    L: SessionDatagramLink,
    F: FnMut(IterationEvent<'_, '_>),
{
    let Some(mut pump) = SessionPump::try_new(runtime, link, actions, entropy, config) else {
        return DriverOutcome::Refused;
    };
    loop {
        if let Some(outcome) = pump.step(&mut on_event) {
            return outcome;
        }
        yield_now().await;
    }
}

/// What writes a session's reassembly Router in its pump's field
/// ([`SessionPump::with_router_in`]): a value of a type that can be named, which is what lets an
/// engine name the task its session runs as ([`RouterSessionTask`]), and so the bytes of the
/// task's cell.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
pub trait MakeRouter<R> {
    /// Write the Router in `place` and lend it back.
    fn make_in(self, place: &mut MaybeUninit<R>) -> &mut R;
}

/// The place a session lends its one Router in is its own maker: the pump holds the place, and
/// the Router stays the session's, lent to the pump for the length of the session's step.
#[cfg(all(
    feature = "reassembly",
    feature = "alloc",
    not(feature = "session-slot")
))]
impl<D, H> MakeRouter<wz_session_core::unicast_rx::RouterLend<D, H>>
    for wz_session_core::unicast_rx::RouterLend<D, H>
{
    fn make_in(
        self,
        place: &mut MaybeUninit<wz_session_core::unicast_rx::RouterLend<D, H>>,
    ) -> &mut wz_session_core::unicast_rx::RouterLend<D, H> {
        place.write(self)
    }
}

/// A link's own buffers, one for each channel (`wz_session_core::face_rejoin`), are their own
/// maker: the pump holds them as the receive's stage, and nothing is lent to it.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
impl<const SLOTS: usize, const CAP: usize, S, P>
    MakeRouter<wz_session_core::face_rejoin::FaceRejoin<SLOTS, CAP, S, P>>
    for wz_session_core::face_rejoin::FaceRejoin<SLOTS, CAP, S, P>
where
    S: wz_session_core::chain_staging::ChainStaging<SLOTS, CAP>,
{
    fn make_in(
        self,
        place: &mut MaybeUninit<wz_session_core::face_rejoin::FaceRejoin<SLOTS, CAP, S, P>>,
    ) -> &mut wz_session_core::face_rejoin::FaceRejoin<SLOTS, CAP, S, P> {
        place.write(self)
    }
}

/// A stage its session chose at its open (`wz_session_core::unicast_rx::ChosenStage`) is its own
/// maker, as each stage it may hold is: the pump holds it as the receive's stage.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
impl<R, O> MakeRouter<wz_session_core::unicast_rx::ChosenStage<R, O>>
    for wz_session_core::unicast_rx::ChosenStage<R, O>
{
    fn make_in(
        self,
        place: &mut MaybeUninit<wz_session_core::unicast_rx::ChosenStage<R, O>>,
    ) -> &mut wz_session_core::unicast_rx::ChosenStage<R, O> {
        place.write(self)
    }
}

/// A session's task over a reassembly Router its maker builds: a session whose fragment chains
/// stage into buffers its session's arena lent.
///
/// The task is a [`RouterSessionTask`] whose cell is claimed first and whose parts are then
/// written in it one by one, which builds the pump in its own memory when it first runs, and
/// `make_router` writes the Router in the pump's field: neither the task, nor the pump, nor what
/// they are made of is gathered into a value of this frame and moved into the cell. The pump is
/// dropped with the task, whether the session ended or the task was dropped before. A task the
/// runtime refuses (a table reserved too small for it, or full) is counted by the runtime and
/// answered with why, the maker and what it was to be made of dropped unmade: an engine that
/// reserved its tables at its open tells its program the session has no room, where a handle that
/// reads as a shut runtime would say the session ended.
/// Out of line: the task's future is built here, apart from the frame and body of the caller.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
#[inline(never)]
pub fn spawn_session_with_router<C, L, R, M, F, K, D>(
    local: &CoopLocalSet<C>,
    fields: PumpFields<C, L, D, K>,
    make_router: M,
    on_event: F,
) -> Result<CoopLocalJoinHandle<DriverOutcome>, wz_runtime_core::error::SpawnRefusal>
where
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    R: RxReassembly + 'static,
    M: MakeRouter<R> + 'static,
    F: EventSink + 'static,
    K: LockKind,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    let mut task = local.claim_local::<RouterSessionTask<C, L, R, M, F, K, D>>()?;
    // The local set's runtime, read under the lock type of the session's values and as sending
    // through the type of its link's sink.
    let runtime: CoopRuntime<C, D, K> = local.runtime().retyped();
    let at = task.as_mut_ptr();
    // SAFETY: the place is this claim's alone, long enough and aligned for the task. Every field of
    // the task is written in it here, once, before the task starts: the parts whole, in the place
    // marked as holding them, and the rest of the task beside them.
    unsafe {
        let parts = Becomes::hold_parts_at(core::ptr::addr_of_mut!((*at).place));
        core::ptr::addr_of_mut!((*parts).runtime).write(runtime);
        core::ptr::addr_of_mut!((*parts).fields).write(fields);
        core::ptr::addr_of_mut!((*parts).make_router).write(make_router);
        core::ptr::addr_of_mut!((*at).on_event).write(on_event);
        core::ptr::addr_of_mut!((*at)._pinned).write(core::marker::PhantomPinned);
        Ok(task.start_in())
    }
}

/// The task a session runs as on the heap profile ([`spawn_session_with_router`]): a future of a
/// type an engine can name, so the bytes of its cell are a constant of the types it is made of
/// ([`router_session_task_bytes`]) and a runtime can reserve cells of that size before the session
/// opens. It builds the session's pump in its own memory at its first poll, then steps the session
/// once each poll and yields, as a loop of [`SessionPump::step`] and [`yield_now`] does.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
pub struct RouterSessionTask<C, L, R, M, F, K = crate::sync::Shared, D = dyn BoxedLinkDriver>
where
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    R: RxReassembly + 'static,
    K: LockKind,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    /// What the pump is made of until the task first runs, and then the pump, in the same bytes.
    place: TaskPlace<C, L, R, M, K, D>,
    on_event: F,
    /// The pump is built in `place` and points into itself: the task stays where it is polled.
    _pinned: core::marker::PhantomPinned,
}

/// The place a [`RouterSessionTask`] holds its pump's parts in, and then its pump.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
type TaskPlace<C, L, R, M, K, D> = Becomes<PumpParts<C, L, M, K, D>, SessionPump<C, L, D, R, K>>;

/// What a [`RouterSessionTask`] builds its pump of.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
struct PumpParts<C: ClockSource + 'static, L, M, K: LockKind, D: BoxedLinkDriver + ?Sized + 'static>
{
    runtime: CoopRuntime<C, D, K>,
    fields: PumpFields<C, L, D, K>,
    make_router: M,
}

#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
impl<C, L, R, M, F, K, D> core::future::Future for RouterSessionTask<C, L, R, M, F, K, D>
where
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    R: RxReassembly + 'static,
    M: MakeRouter<R>,
    F: EventSink,
    K: LockKind,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    type Output = DriverOutcome;

    fn poll(
        self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<DriverOutcome> {
        // SAFETY: nothing is moved out of the pinned task but the parts, which nothing points
        // into; the pump is built in `place` and stays there, as the task does (`PhantomPinned`).
        let this = unsafe { self.get_unchecked_mut() };
        let built = this.place.build(|parts, slot| {
            let PumpParts {
                runtime,
                fields,
                make_router,
            } = parts;
            SessionPump::with_router_in(slot, runtime, fields, |router| make_router.make_in(router))
        });
        // A pump its maker did not build in its place is no session to drive: the task ends.
        let Some(pump) = built else {
            return core::task::Poll::Ready(DriverOutcome::Terminated);
        };
        match pump.step(&mut this.on_event) {
            Some(outcome) => core::task::Poll::Ready(outcome),
            None => {
                // Yield: the task is ready again at once, after the executor has gone round.
                cx.waker().wake_by_ref();
                core::task::Poll::Pending
            }
        }
    }
}

/// The bytes of the cell that holds the task of a session over these types
/// ([`RouterSessionTask`]) and its outcome: the size a runtime reserved before the session opens
/// gives its cells, so that a layer that grows is a number that follows and not a spawn that is
/// refused ([`wz_runtime_core::error::SpawnRefusal::TooLarge`]).
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
pub const fn router_session_task_bytes<C, L, R, M, F, K, D>() -> usize
where
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    R: RxReassembly + 'static,
    M: MakeRouter<R>,
    F: EventSink,
    K: LockKind,
    D: BoxedLinkDriver + ?Sized + 'static,
{
    crate::executor::cell_bytes_for::<RouterSessionTask<C, L, R, M, F, K, D>>()
}

/// The bytes a task's pump is built in, which hold what the pump is made of until it is: the parts
/// and the pump share them, so the task's cell is as large as the larger of the two and not their
/// sum. The parts are taken out whole before the pump is written over them, and whichever the place
/// holds is dropped with it.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
struct Becomes<P, T> {
    place: MaybeUninit<Shared<P, T>>,
    stage: Stage,
}

/// The parts or the value, in one place.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
union Shared<P, T> {
    parts: ManuallyDrop<P>,
    value: ManuallyDrop<T>,
}

/// What a [`Becomes`] holds.
#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The parts, not yet taken.
    Parts,
    /// The value, built of them.
    Built,
    /// Nothing: the parts were taken and no value was built.
    Empty,
}

#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
impl<P, T> Becomes<P, T> {
    /// A place that holds `parts`.
    #[cfg(test)]
    fn new(parts: P) -> Self {
        Self {
            place: MaybeUninit::new(Shared {
                parts: ManuallyDrop::new(parts),
            }),
            stage: Stage::Parts,
        }
    }

    /// The parts of the place at `at`, which is marked as holding them: where a task made in its
    /// cell writes them, so they are not gathered into a value moved into the place.
    ///
    /// # Safety
    /// `at` is valid for writes and aligned for the place, and a whole `P` is written at the
    /// pointer answered before the place is read or dropped.
    unsafe fn hold_parts_at(at: *mut Self) -> *mut P {
        // SAFETY: the caller's contract. `MaybeUninit<Shared<P, T>>` lays out as the union, and
        // the union's parts as a `P`, as `ManuallyDrop<P>` does.
        unsafe {
            core::ptr::addr_of_mut!((*at).stage).write(Stage::Parts);
            let shared = core::ptr::addr_of_mut!((*at).place).cast::<Shared<P, T>>();
            core::ptr::addr_of_mut!((*shared).parts).cast::<P>()
        }
    }

    /// The value built here, built first when the place still holds its parts: they are taken
    /// out and handed to `make`, which writes the value in the place it is handed and lends it
    /// back. A maker that builds nothing answers `None`, and so does this; one that lends back
    /// anything but the place it was handed has not written it there, and is refused the same way.
    /// Either way the place holds nothing after, and `None` is the answer from then on.
    fn build(
        &mut self,
        make: impl FnOnce(P, &mut MaybeUninit<T>) -> Option<&mut T>,
    ) -> Option<&mut T> {
        let at = self.place.as_mut_ptr();
        if self.stage == Stage::Parts {
            // SAFETY: the place holds the parts, untaken; they are read out once, and the stage
            // says the place holds nothing before anything else is done with it.
            let parts = ManuallyDrop::into_inner(unsafe {
                core::ptr::read(core::ptr::addr_of!((*at).parts))
            });
            self.stage = Stage::Empty;
            // SAFETY: the value's field of the place, as the uninitialised place
            // `MaybeUninit<T>` lays out as a `T`, as `ManuallyDrop<T>` does.
            let slot =
                unsafe { &mut *core::ptr::addr_of_mut!((*at).value).cast::<MaybeUninit<T>>() };
            let place: *const T = slot.as_ptr();
            let made: *const T = make(parts, slot)?;
            if !core::ptr::eq(made, place) {
                return None;
            }
            self.stage = Stage::Built;
        }
        if self.stage != Stage::Built {
            return None;
        }
        // SAFETY: the stage says the value is written here, by the maker that lent it back.
        Some(unsafe { &mut *core::ptr::addr_of_mut!((*at).value).cast::<T>() })
    }
}

#[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
impl<P, T> Drop for Becomes<P, T> {
    fn drop(&mut self) {
        let at = self.place.as_mut_ptr();
        // SAFETY: the stage says which of the two the place holds; it is dropped here alone, once.
        unsafe {
            match self.stage {
                Stage::Parts => ManuallyDrop::drop(&mut *core::ptr::addr_of_mut!((*at).parts)),
                Stage::Built => ManuallyDrop::drop(&mut *core::ptr::addr_of_mut!((*at).value)),
                Stage::Empty => {}
            }
        }
    }
}

// ───────────── the pump in a cell of a table the image declares ─────────────
//
// Fixed-memory step S6. A pump is the engine (1160 to 1264 bytes on the microbit
// image), the handles it holds, the record buffer and, with `reassembly`, the
// table its fragments are staged into. Built into a future by `session_task` it
// lives wherever that future is spawned; here it lives in a CELL of a table the
// image declares, one cell per session it can run, and the task that drives it is a
// reference to that cell.

/// Why a pump could not be put in a cell: every cell of the table is taken. The
/// refusal is counted ([`PumpSlots::refused`]) and the session the pump was to run
/// is dropped, which gives its own slot back.
#[cfg(feature = "session-slot")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpsFull;

/// A session that could not be run as a task, and why.
#[cfg(feature = "session-slot")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSpawnRefused {
    /// Every cell of the pump table is taken.
    NoPumpCell,
    /// The task table refused the task.
    Task(wz_runtime_core::error::SpawnRefusal),
}

/// One cell of a [`PumpSlots`] table.
#[cfg(feature = "session-slot")]
struct PumpCell<C: ClockSource, L: SessionDatagramLink, D: BoxedLinkDriver + ?Sized + 'static> {
    taken: Mutex<Cell<bool>>,
    pump: UnsafeCell<MaybeUninit<SessionPump<C, L, D>>>,
    /// With `reassembly`, the table the pump's fragments are staged into: one per
    /// pump, in the pump's own cell.
    #[cfg(feature = "reassembly")]
    pool: UnsafeCell<MaybeUninit<crate::reassembly_pool_mcu::ReassemblyPoolMcu>>,
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource, L: SessionDatagramLink, D: BoxedLinkDriver + ?Sized + 'static>
    PumpCell<C, L, D>
{
    const fn new() -> Self {
        Self {
            taken: Mutex::new(Cell::new(false)),
            pump: UnsafeCell::new(MaybeUninit::uninit()),
            #[cfg(feature = "reassembly")]
            pool: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }
}

/// What a network stack gives the slot profile's session host
/// (`wz_session_mcu::slot_host::SessionHost`): the types of its link, and how the pump of a
/// session is built from them. The host is written once for every stack and a stack states
/// these three types and one function; the trait sits here, beside [`SessionDatagramLink`],
/// so that a stack's own crate names it without taking the host with it.
#[cfg(feature = "session-slot")]
pub trait SlotStack: 'static {
    /// The link driver a session holds in its slot: the outbound half the session's actions
    /// send through, and (usually) the datagram queue the pump reads.
    type Driver: wz_session_core::link::BoxedLinkDriver + 'static;
    /// What the drive loop pumps for a session: it services the stack and takes the next
    /// datagram, reaching the driver through a handle to the slot that holds it.
    type Pump: SessionDatagramLink + 'static;
    /// What an accepted session carries beyond a dialled one, held for as long as it runs and
    /// given back when it ends: the listener's lane. A stack with no listener names `()`.
    type Lane;

    /// The pump for the session whose driver `driver` is the handle to; `lane` is the
    /// listener's lane for an accepted session and `None` for a dialled one.
    fn pump(
        &self,
        driver: wz_session_core::session_slot::SlotDriver<Self::Driver>,
        lane: Option<Self::Lane>,
    ) -> Self::Pump;
}

/// How a stack opens the driver of a dial: a socket on a port it picks, with every send going to
/// the end the locator names. The socket comes out of whatever the stack keeps for it (lwIP's pool
/// the image declared; Zephyr's descriptors), and a stack with none left answers
/// [`LinkOpenError::Exhausted`]. Written beside [`SlotStack`] for the reason that one is.
#[cfg(feature = "session-slot")]
pub trait Bind<D> {
    /// Whether the stack opens links to an IPv6 end. `false` for a stack built without IPv6:
    /// what reads an endpoint for it refuses a bracketed address as one it never dials and reads
    /// IPv4 text alone, so an image of such a stack carries no reader of IPv6 text. A constant,
    /// for that reason, as `DatagramSocket::CAN_SET_RECEIVE_TIMEOUT` is.
    const IPV6: bool = true;

    /// The driver of a link that dials `to`; a protocol the stack has no link for
    /// is [`LinkOpenError::Unsupported`].
    fn bind(&mut self, to: Locator) -> Result<D, LinkOpenError>;

    /// [`Self::bind`], written into `out`, the place the driver is kept (a session's slot):
    /// `out` is written exactly when `Ok` is answered. A stack that builds its driver there
    /// leaves no copy of it in the frames of the claim that asks for it, which a stream link's
    /// handshake runs beneath; this form moves the returned driver in.
    fn bind_in(&mut self, to: Locator, out: &mut MaybeUninit<D>) -> Result<(), LinkOpenError> {
        out.write(self.bind(to)?);
        Ok(())
    }

    /// [`Self::bind_in`] of a dial of `peer`'s endpoint, `to` one of its addresses: a stack whose
    /// links know their peer by more than an address hands the endpoint on as the heap profile's
    /// dial does (`StreamDial::dial_for`), so a secure channel reads the host name the endpoint
    /// writes by the one reading. The default dials `to` as no endpoint's, and refuses an endpoint
    /// that names the NIC its socket is bound to (`crate::udp_link::endpoint_interface`), as a stack
    /// that hands no text on binds no socket by it.
    fn bind_in_for(
        &mut self,
        to: Locator,
        peer: crate::stream_link::DialPeer<'_>,
        out: &mut MaybeUninit<D>,
    ) -> Result<(), LinkOpenError> {
        if crate::udp_link::endpoint_interface(peer.endpoint()).is_some() {
            return Err(LinkOpenError::Unsupported);
        }
        self.bind_in(to, out)
    }

    /// The longest, in milliseconds, a stream dial the stack makes from now on waits for its
    /// connection: the time the dialler gives a link to open, told before it dials, as
    /// `SessionLinks::hold_dials_to` tells the heap profile's links. A stack told nothing waits
    /// as its dial does. The default ignores it, as a stack whose dials do not wait does.
    fn hold_dials_to(&mut self, wait_ms: u64) {
        let _ = wait_ms;
    }
}

/// How a stack takes the link of a session the other end opened: the listening half of [`Bind`].
/// An acceptor is a value the node holds and polls from its loop; it owns the listening port, and
/// what it yields is the driver of a link whose peer is already connected, so a session opened
/// over it takes the acceptor's role at the handshake and nothing else differs from a dial.
#[cfg(feature = "session-slot")]
pub trait Accept<D> {
    /// The link of the connection waiting on the port, `Ok(None)` when none waits. A stack with
    /// no buffer free for it is [`LinkOpenError::Exhausted`], and the connection is closed, which
    /// is how its peer learns the node is full (a connection left queued would hold the peer in a
    /// handshake that never starts).
    fn accept(&mut self) -> Result<Option<D>, LinkOpenError>;
}

/// The acceptor of a node that listens on nothing: no connection ever waits.
#[cfg(feature = "session-slot")]
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAccept;

#[cfg(feature = "session-slot")]
impl<D> Accept<D> for NoAccept {
    fn accept(&mut self) -> Result<Option<D>, LinkOpenError> {
        Ok(None)
    }
}

/// The pump of a stack whose driver is itself the datagram link: the drive loop's calls go to
/// the driver in the slot, through the handle that keeps the slot for as long as the loop
/// reads. The second field is the lane an admitted session holds ([`SlotStack::Lane`]), kept
/// for as long as the pump runs and given back when it ends; with the default `A` it is no
/// byte at all.
#[cfg(feature = "session-slot")]
pub struct DriverPump<D: 'static, A: 'static = core::convert::Infallible>(
    pub wz_session_core::session_slot::SlotDriver<D>,
    pub Option<A>,
);

#[cfg(feature = "session-slot")]
impl<D: SessionDatagramLink + 'static, A: 'static> SessionDatagramLink for DriverPump<D, A> {
    fn service(&self) {
        self.0.service();
    }

    fn service_within(&self, max_wait_us: u64) {
        self.0.service_within(max_wait_us);
    }

    fn uses_wake_budget(&self) -> bool {
        self.0.uses_wake_budget()
    }

    fn next_unit(&self) -> Option<HeldUnit> {
        self.0.next_unit()
    }

    fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        self.0.unit_over(unit, after)
    }

    #[inline(always)]
    fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        self.0.unit_after(unit, by)
    }

    fn lost(&self) -> Option<LostCause> {
        self.0.lost()
    }

    #[cfg(feature = "dtls")]
    fn sealed(&self) -> Result<bool, LostCause> {
        self.0.sealed()
    }

    fn part_came(&self) -> bool {
        self.0.part_came()
    }

    #[cfg(feature = "hears-parts")]
    fn held_part(&self) -> Option<HeldUnit> {
        self.0.held_part()
    }

    fn holds_input(&self) -> bool {
        self.0.holds_input()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn waits_for_buffer(&self) -> bool {
        self.0.waits_for_buffer()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn may_hold_unread(&self) -> bool {
        self.0.may_hold_unread()
    }

    #[cfg(feature = "session-unicast-accept")]
    fn behind_another(&self) -> bool {
        self.0.behind_another()
    }

    #[cfg(wz_link_owes)]
    fn owes_write(&self) -> bool {
        self.0.owes_write()
    }

    #[cfg(wz_link_owes)]
    fn owes_write_if_free(&self) -> Option<bool> {
        self.0.owes_write_if_free()
    }

    #[cfg(wz_link_owes)]
    fn took_owed(&self) -> bool {
        self.0.took_owed()
    }

    #[cfg(wz_link_owes)]
    fn peer_counts(&self) -> Option<PeerCounts> {
        self.0.peer_counts()
    }

    #[cfg(wz_link_owes)]
    fn silent_for(&self, silent_us: u64) {
        self.0.silent_for(silent_us);
    }

    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        self.0.write_owed_now()
    }

    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        self.0.read_ahead(by)
    }

    #[cfg(wz_link_owes)]
    fn take_back(&self, store: &dyn InputStore) -> bool {
        self.0.take_back(store)
    }

    fn loses_untold(&self) -> bool {
        self.0.loses_untold()
    }

    fn close_turn(&self, now_us: u64) -> CloseTurn {
        self.0.close_turn(now_us)
    }

    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        self.0.read_out_turn(now_us)
    }

    fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        self.0.asking_turn(asks, now_us)
    }

    fn wait_to_read_out(&self) {
        self.0.wait_to_read_out();
    }

    #[cfg(feature = "transport-lowlatency")]
    fn lean_framing(&self) {
        self.0.lean_framing()
    }
}

/// The pump table an image declares: `N` cells, each holding the pump of one
/// session, in a `static`. The pump's counterpart of `wz_session_core`'s
/// `SessionSlots`, and declared the same way:
///
/// ```ignore
/// static PUMPS: PumpSlots<BoardClock, LwipPump<&'static LwipLink>, 3, LwipBody<&'static LwipLink>> =
///     PumpSlots::new();
/// let pump = PUMPS.claim(runtime.clone(), link, actions, entropy, config)?;
/// spawn_pump(&local, pump, on_event)?;
/// ```
///
/// [`claim`](PumpSlots::claim) builds the pump IN a free cell, or refuses and
/// counts. The pump is freed (dropped in place, its cell free for the next) when
/// its [`PumpRef`] is dropped, which is when the task that drives it ends or is
/// swept.
///
/// Like the session table, it is `Sync` by the profile's rule and not by any
/// means a compiler can check: a pump is driven by ONE cooperative task on one
/// core, and claiming and freeing are critical sections.
#[cfg(feature = "session-slot")]
pub struct PumpSlots<
    C: ClockSource,
    L: SessionDatagramLink + 'static,
    const N: usize,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
> {
    cells: [PumpCell<C, L, D>; N],
    refused: Mutex<Cell<u32>>,
    /// The most cells the table has had taken at once: zero-sized unless the build keeps the mark
    /// (`pool-monitor`), so the table is the size it was.
    high: Mutex<Cell<wz_session_core::pool_gauge::HighWater>>,
}

// SAFETY: the profile's rule, stated on the type. The cell's pump is written by the
// one claimant of the cell (its `taken` flag, set inside a critical section) and
// reached only through that claimant's `PumpRef`.
#[cfg(feature = "session-slot")]
unsafe impl<
        C: ClockSource,
        L: SessionDatagramLink + 'static,
        const N: usize,
        D: BoxedLinkDriver + ?Sized + 'static,
    > Sync for PumpSlots<C, L, N, D>
{
}

#[cfg(feature = "session-slot")]
impl<
        C: ClockSource,
        L: SessionDatagramLink + 'static,
        const N: usize,
        D: BoxedLinkDriver + ?Sized + 'static,
    > PumpSlots<C, L, N, D>
{
    /// A table of free cells.
    pub const fn new() -> Self {
        Self {
            cells: [const { PumpCell::new() }; N],
            refused: Mutex::new(Cell::new(0)),
            high: Mutex::new(Cell::new(wz_session_core::pool_gauge::HighWater::new())),
        }
    }

    /// How many cells the table has.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many cells hold a pump.
    pub fn in_use(&self) -> usize {
        self.cells
            .iter()
            .filter(|cell| crate::cs::with(|cs| cell.taken.borrow(cs).get()))
            .count()
    }

    /// How many claims were refused for want of a free cell.
    pub fn refused(&self) -> u32 {
        crate::cs::with(|cs| self.refused.borrow(cs).get())
    }

    /// The bytes this table takes in the image's `.bss`, with each cell's pump (and,
    /// with `reassembly`, its staging table).
    pub const fn size_bytes() -> usize {
        core::mem::size_of::<Self>()
    }

    /// Build the pump of one session in a free cell: the engine, the role's
    /// activation, the handles. `None` of that is built when no cell is free, and
    /// what the caller offered (the link and the handle to the session, which hold
    /// their own slots) is dropped, so a refused pump leaves nothing taken.
    ///
    /// With `reassembly` the pump stages its fragments into a table that lies in the
    /// same cell, handed to the pump as `PoolStorage::Static`.
    pub fn claim(
        &'static self,
        runtime: CoopRuntime<C, D>,
        link: L,
        actions: SessionHandle<C, D>,
        entropy: SessionEntropy,
        config: SessionDriveConfig,
    ) -> Result<PumpRef<C, L, D>, PumpsFull> {
        let cell = self.cells.iter().find(|cell| {
            crate::cs::with(|cs| {
                let taken = cell.taken.borrow(cs);
                !taken.replace(true)
            })
        });
        let Some(cell) = cell else {
            crate::cs::with(|cs| {
                let refused = self.refused.borrow(cs);
                refused.set(refused.get().saturating_add(1));
            });
            return Err(PumpsFull);
        };
        // The cell is taken: the mark is what the table holds now, if that is the most so far.
        #[cfg(feature = "pool-monitor")]
        {
            let held = self.in_use();
            crate::cs::with(|cs| {
                let high = self.high.borrow(cs);
                let mut mark = high.get();
                mark.note(held);
                high.set(mark);
            });
        }
        #[cfg(feature = "reassembly")]
        let arena = {
            // SAFETY: the cell is `taken` by this call alone, and its pool is only
            // ever reached through the pump built here.
            let place = unsafe { &mut *cell.pool.get() };
            ReassemblyArena::new(PoolStorage::zeroed_in(place))
        };
        #[cfg(feature = "reassembly")]
        let reasm = DefaultStage::new(arena);
        // SAFETY: the cell is `taken` by this call alone, and its pump is
        // uninitialised: either it was never written or its last pump was dropped
        // in place by the `PumpRef` that freed the cell. The pump is built in the cell,
        // not returned and written: no copy of it is on this stack.
        unsafe {
            SessionPump::build_in(
                &mut *cell.pump.get(),
                runtime,
                PumpFields {
                    link,
                    actions,
                    entropy,
                    config,
                },
                // `MaybeUninit::write` lends back the place it wrote, so the transport is written.
                #[cfg(feature = "reassembly")]
                |transport, timeouts| {
                    let _ =
                        UnicastTransport::init_in(transport, timeouts, |slot| slot.write(reasm));
                },
                #[cfg(not(feature = "reassembly"))]
                |transport, timeouts| {
                    let _ = UnicastTransport::init_in(transport, timeouts, |slot| slot.write(()));
                },
            );
        }
        Ok(PumpRef { cell })
    }
}

#[cfg(feature = "session-slot")]
impl<
        C: ClockSource,
        L: SessionDatagramLink + 'static,
        const N: usize,
        D: BoxedLinkDriver + ?Sized + 'static,
    > Default for PumpSlots<C, L, N, D>
{
    fn default() -> Self {
        Self::new()
    }
}

/// The table says its state as a pool (`pool-monitor`): its cells, those taken, the most taken at
/// once where the build keeps the mark, and the claims it refused.
#[cfg(feature = "session-slot")]
impl<
        C: ClockSource,
        L: SessionDatagramLink + 'static,
        const N: usize,
        D: BoxedLinkDriver + ?Sized + 'static,
    > wz_session_core::pool_gauge::PoolGauge for PumpSlots<C, L, N, D>
{
    fn pool_stat(&self, name: &'static str) -> wz_session_core::pool_gauge::PoolStat {
        wz_session_core::pool_gauge::PoolStat {
            name,
            capacity: u32::try_from(N).unwrap_or(u32::MAX),
            in_use: u32::try_from(self.in_use()).unwrap_or(u32::MAX),
            high_water: crate::cs::with(|cs| self.high.borrow(cs).get().get()),
            refused: u64::from(self.refused()),
        }
    }
}

/// The exclusive handle to a pump in its cell. Dropping it drops the pump in place
/// and frees the cell. The task that drives a pump ([`pump_task`]) owns it.
#[cfg(feature = "session-slot")]
pub struct PumpRef<
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    D: BoxedLinkDriver + ?Sized + 'static = dyn BoxedLinkDriver,
> {
    cell: &'static PumpCell<C, L, D>,
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource, L: SessionDatagramLink + 'static, D: BoxedLinkDriver + ?Sized + 'static> Deref
    for PumpRef<C, L, D>
{
    type Target = SessionPump<C, L, D>;

    fn deref(&self) -> &SessionPump<C, L, D> {
        // SAFETY: a `PumpRef` exists only for a cell whose pump was written by
        // `claim` and not yet dropped, and it is the cell's one reference.
        unsafe { (*self.cell.pump.get()).assume_init_ref() }
    }
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource, L: SessionDatagramLink + 'static, D: BoxedLinkDriver + ?Sized + 'static>
    DerefMut for PumpRef<C, L, D>
{
    fn deref_mut(&mut self) -> &mut SessionPump<C, L, D> {
        // SAFETY: as for `deref`, and `&mut self` is the cell's one reference.
        unsafe { (*self.cell.pump.get()).assume_init_mut() }
    }
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource, L: SessionDatagramLink + 'static, D: BoxedLinkDriver + ?Sized + 'static> Drop
    for PumpRef<C, L, D>
{
    fn drop(&mut self) {
        // SAFETY: the cell holds this handle's pump, written by `claim` and dropped
        // only here; the flag is cleared after, so no claim can write over it first.
        unsafe { (*self.cell.pump.get()).assume_init_drop() };
        crate::cs::with(|cs| self.cell.taken.borrow(cs).set(false));
    }
}

/// The session AS A TASK over a pump in a cell: awaits [`yield_now`] between
/// iterations as `session_task` does, and ends with the same [`DriverOutcome`].
/// The future is the pump's handle and the observer and a loop's state, and the pump stays
/// where its table put it.
///
/// An `async move` block and not an `async fn`: the arguments of an `async fn` are kept twice in
/// its future (once as what it was given, once as the locals its body moved them into), and an
/// observer's registries are kilobytes, so the future was twice what it holds. A block uses what
/// it captured where it was put. (Clippy's `manual_async_fn` would write it back as an
/// `async fn`, which is the form this one is written to avoid.)
#[cfg(feature = "session-slot")]
#[allow(clippy::manual_async_fn)]
pub fn pump_task<C, L, D, F>(
    mut pump: PumpRef<C, L, D>,
    mut on_event: F,
) -> impl core::future::Future<Output = DriverOutcome>
where
    C: ClockSource,
    L: SessionDatagramLink + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
    F: EventSink,
{
    async move {
        loop {
            if let Some(outcome) = pump.step(&mut on_event) {
                return outcome;
            }
            yield_now().await;
        }
    }
}

/// The bytes of a task cell that holds the task of a session ([`pump_task`]) over these types:
/// the size an image declares for its runtime's cells, as a constant of the types it names, so
/// that a layer that grows is a number that follows and not a spawn that is refused
/// ([`wz_runtime_core::error::SpawnRefusal::TooLarge`]).
#[cfg(feature = "session-slot")]
pub const fn pump_task_cell_bytes<C, L, D, F>() -> usize
where
    C: ClockSource,
    L: SessionDatagramLink + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
    F: EventSink,
{
    crate::executor::cell_bytes_of(pump_task::<C, L, D, F>)
}

/// Host the pump in `pump` as a task of `local` and return its join handle, or say
/// why not. A refusal is counted (by the pump table when no cell was free, by the
/// runtime's task table otherwise) and the pump, which this call owns, is dropped
/// with its cell and the session it was to run.
#[cfg(feature = "session-slot")]
pub fn spawn_pump<C, L, D, F>(
    local: &CoopLocalSet<C>,
    pump: PumpRef<C, L, D>,
    on_event: F,
) -> Result<CoopLocalJoinHandle<DriverOutcome>, SessionSpawnRefused>
where
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
    F: EventSink + 'static,
{
    spawn_pump_with(local, pump, move || on_event)
}

/// [`spawn_pump`] for an observer `make` builds once a task cell is taken, as the task's
/// future is built: an observer made by the caller is a value in the caller's frame and
/// again in the task's future, two copies of its registries (kilobytes) on one path, and a
/// task table that refuses has made one for nothing. A refusal drops `make` unrun.
#[cfg(feature = "session-slot")]
pub fn spawn_pump_with<C, L, D, F>(
    local: &CoopLocalSet<C>,
    pump: PumpRef<C, L, D>,
    make: impl FnOnce() -> F,
) -> Result<CoopLocalJoinHandle<DriverOutcome>, SessionSpawnRefused>
where
    C: ClockSource + 'static,
    L: SessionDatagramLink + 'static,
    D: BoxedLinkDriver + ?Sized + 'static,
    F: EventSink + 'static,
{
    local
        .spawn_local_with(move || pump_task(pump, make()))
        .map_err(SessionSpawnRefused::Task)
}

#[cfg(all(test, feature = "held-sessions", not(feature = "session-slot")))]
mod wake_budget_tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use wz_session_core::link::LinkSendOutcome;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::session_init_params::SessionInitParams;
    use wz_session_core::session_timeouts::SessionTimeouts;
    use wz_session_core::signing_key::SigningKey;

    #[cfg(feature = "session-unicast-accept")]
    use wz_session_core::driver_loop::DriverLoopOutcome;

    use crate::session_runtime::SessionEntropy;
    use crate::time::{ClockSource, CoopTime};
    use crate::CoopRuntime;

    #[derive(Clone, Copy)]
    struct Stopped;
    impl ClockSource for Stopped {
        fn now_us(&self) -> u64 {
            1_000_000
        }
    }

    /// A link that takes the permission to wait and records what it was told it could wait, and
    /// says it is gone when the test says so.
    #[derive(Default)]
    struct Recording {
        budgets: RefCell<Vec<u64>>,
        gone: core::cell::Cell<Option<LostCause>>,
        /// How many times the link was asked for a datagram.
        reads: core::cell::Cell<u32>,
        /// What the link says is left until it ends at its peer's expiry.
        #[cfg(feature = "link-expiry")]
        expiry_left_ms: core::cell::Cell<Option<u64>>,
        /// How many times the link was asked how long is left.
        #[cfg(feature = "link-expiry")]
        expiry_asks: core::cell::Cell<u32>,
        /// What the link says of its making: `None` made from the start.
        #[cfg(feature = "dtls")]
        sealed: core::cell::Cell<Option<Result<bool, LostCause>>>,
        /// What the link says is left until its own layer's timer falls due.
        #[cfg(feature = "dtls")]
        step_due_ms: core::cell::Cell<Option<u64>>,
    }

    impl SessionDatagramLink for Recording {
        fn service(&self) {}
        fn service_within(&self, max_wait_us: u64) {
            self.budgets.borrow_mut().push(max_wait_us);
        }
        fn uses_wake_budget(&self) -> bool {
            true
        }
        fn next_unit(&self) -> Option<super::HeldUnit> {
            self.reads.set(self.reads.get() + 1);
            None
        }
        fn unit_over(&self, _unit: super::HeldUnit, _after: super::AfterUnit) -> bool {
            false
        }
        fn lost(&self) -> Option<LostCause> {
            self.gone.get()
        }
        #[cfg(feature = "link-expiry")]
        fn expiry_left_ms(&self) -> Option<u64> {
            self.expiry_asks.set(self.expiry_asks.get() + 1);
            self.expiry_left_ms.get()
        }
        #[cfg(feature = "dtls")]
        fn sealed(&self) -> Result<bool, LostCause> {
            self.sealed.get().unwrap_or(Ok(true))
        }
        #[cfg(feature = "dtls")]
        fn step_due_ms(&self) -> Option<u64> {
            self.step_due_ms.get()
        }
    }

    struct Null;
    impl BoxedLinkDriver for Null {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    struct Counting(u8);
    impl wz_session_core::entropy::EntropySource for Counting {
        fn try_fill_bytes(
            &mut self,
            buf: &mut [u8],
        ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
            for slot in buf.iter_mut() {
                *slot = self.0;
                self.0 = self.0.wrapping_add(1);
            }
            Ok(())
        }
    }

    fn params() -> SessionInitParams {
        SessionInitParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [0x0A, 0x0B, 0x0C, 0x0D].into(),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: wz_session_core::session_init_params::cookie_bytes([0u8; 16]),
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
            cookie_signing_key: SigningKey::new(vec![7u8; 32])
                .expect(">=32-byte key")
                .into(),
            region: None,
        }
    }

    /// The hold on a session's sink the tests' sessions send through ([`held`]).
    type HeldNull = crate::owned_session::SessionLinkHold<
        Stopped,
        dyn wz_session_core::link::BoxedLinkDriver,
        crate::sync::Shared,
    >;

    /// The actions of a session that sends through `driver`, opened with the tests' parameters on
    /// `clock`, and the hold that owns the driver, which the test keeps for as long as it sends.
    fn held<C: ClockSource + 'static, X: wz_session_core::link::BoxedLinkDriver + 'static>(
        driver: X,
        clock: CoopTime<C>,
    ) -> crate::owned_session::HeldParts<
        C,
        dyn wz_session_core::link::BoxedLinkDriver,
        crate::sync::Shared,
    > {
        let whole = crate::link_cells::CellRc::try_boxed(driver).expect("the heap has room");
        let Ok(owner) = crate::link_cells::CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        crate::owned_session::held_actions(
            <X as crate::session_drive::DynSink>::owner_into_dyn_sink(owner),
            params(),
            clock,
        )
        .expect("the heap has room")
    }

    /// A pump whose reassembly table the heap has no room for is not made, and the session it was
    /// to run answers `Refused` without reading its link; with room, the same session runs.
    /// Turned red by `try_new` making the table with `handle_alloc_error`, or by `run_session`
    /// not answering a pump it could not make.
    #[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
    #[test]
    fn a_session_whose_pump_the_heap_has_no_room_for_is_refused() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock);
        let link = Rc::new(Recording::default());
        let config = || SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: Some(1),
        };
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let outcome = crate::table_tests::refused(|| {
            run_session(&runtime, link.clone(), &actions, entropy, config(), |_| {})
        });
        assert_eq!(outcome, DriverOutcome::Refused);
        assert_eq!(link.reads.get(), 0, "a refused session reads nothing");
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let outcome = run_session(&runtime, link.clone(), &actions, entropy, config(), |_| {});
        assert_eq!(outcome, DriverOutcome::IterationLimit);
    }

    /// The iteration cap is the pump's loop's and not its link's record's: a pump capped at no
    /// iteration answers its step and its service with the cap, and the record it holds, served by
    /// a driver that runs no loop, is served all the same. Turned red by a cap kept in the record,
    /// or by a pump whose service is not counted against its cap.
    #[test]
    fn the_iteration_cap_is_the_pumps_and_not_its_records() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let now_ms = clock.now_monotonic_ms();
        let link = Rc::new(Recording::default());
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: Some(0),
        };
        let mut pump = SessionPump::try_new(runtime, link.clone(), actions, entropy, config)
            .expect("the heap has room");
        let mut none = |_event: IterationEvent<'_, '_>| {};
        assert_eq!(
            pump.step(&mut none),
            Some(DriverOutcome::IterationLimit),
            "a pump capped at no iteration takes none"
        );
        assert_eq!(
            pump.service_due(now_ms, &mut none),
            Some(DriverOutcome::IterationLimit),
            "a pump's service is counted against its cap"
        );
        assert!(
            link.budgets.borrow().is_empty(),
            "CONTROL: the capped pump serviced no link"
        );
        assert_eq!(
            pump.record.service_due(now_ms, &mut none),
            None,
            "the record is served with no cap"
        );
        assert!(
            !link.budgets.borrow().is_empty(),
            "the record's service stepped the link"
        );
    }

    /// What the second step of an acceptor pump tells its link it may wait, the application layer
    /// having stated a deadline `in_ms` from now (or nothing) after the first.
    fn waited(in_ms: Option<u64>) -> u64 {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        // The session's own clock, whose epoch is its runtime's and not the board's.
        let now_ms = clock.now_monotonic_ms();
        let link = Rc::new(Recording::default());
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: None,
        };
        let mut pump =
            SessionPump::try_new(runtime, link.clone(), actions.clone(), entropy, config)
                .expect("the heap has room");
        // The first step's wait is none: the link's due is read by that step's walk, and the
        // second step's wait is bounded by what it held and the deadline stated between them.
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        actions.set_app_wake_deadline_ms(in_ms.map(|ms| now_ms + ms));
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        let waited = *link.budgets.borrow().last().expect("the link was serviced");
        waited
    }

    /// The events a pump raises over one step, after the application layer stated a deadline
    /// `in_ms` from now, and the deadline left afterwards.
    fn raised(in_ms: Option<u64>) -> (usize, Option<u64>) {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let now_ms = clock.now_monotonic_ms();
        actions.set_app_wake_deadline_ms(in_ms.map(|ms| now_ms + ms));
        let link = Rc::new(Recording::default());
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: None,
        };
        let mut pump = SessionPump::try_new(runtime, link, actions.clone(), entropy, config)
            .expect("the heap has room");
        let mut wakes = 0;
        let _ = pump.step(&mut |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::AppWake) {
                wakes += 1;
            }
        });
        (wakes, actions.app_wake_deadline_ms())
    }

    #[test]
    fn a_deadline_that_has_come_due_raises_one_event_and_is_spent() {
        // The session's steady state raises no event of its own, so without this one the layer
        // that stated a deadline would run only when a datagram or the lease happened to.
        assert_eq!(raised(Some(0)), (1, None), "due: one event, and none left");
        let (wakes, left) = raised(Some(5));
        assert_eq!(wakes, 0, "not yet due: no event");
        assert!(left.is_some(), "and the deadline is kept for when it is");
        assert_eq!(raised(None), (0, None), "none stated: no event");
    }

    /// An acceptor pump over a link that is never read from and the session's actions, its clock
    /// standing still: what the tests of the parts of a step drive.
    fn still_pump() -> (
        HeldNull,
        SessionPump<Stopped, Rc<Recording>>,
        SessionHandle<Stopped>,
        u64,
    ) {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let now_ms = clock.now_monotonic_ms();
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: None,
        };
        let link = Rc::new(Recording::default());
        let pump = SessionPump::try_new(runtime, link, actions.clone(), entropy, config)
            .expect("the heap has room");
        // The hold first, so a caller's bindings let the pump and the actions go before it.
        (hold, pump, actions, now_ms)
    }

    /// The service raises the application layer's deadline that came due, and the take of input
    /// raises none: a driver that takes input at every unit and services only when something is
    /// due leaves the deadline to the service. Turned red by a take of input that does the
    /// bookkeeping of a step, or by a service that skips it.
    #[test]
    fn the_service_raises_what_is_due_and_the_take_of_input_raises_nothing() {
        let (_hold, mut pump, actions, now_ms) = still_pump();
        actions.set_app_wake_deadline_ms(Some(now_ms));
        let mut wakes = 0;
        let SessionPump { record, peer, .. } = &mut pump;
        let taken = record.take_input_now(
            peer,
            now_ms,
            false,
            &mut TakeRest::default(),
            &mut |event: IterationEvent<'_, '_>| {
                if matches!(event, IterationEvent::AppWake) {
                    wakes += 1;
                }
            },
        );
        assert_eq!(taken, TakeEnd::Nothing, "a link with nothing gave a unit");
        assert_eq!(wakes, 0, "the take of input raised the deadline");
        assert!(
            actions.app_wake_deadline_ms().is_some(),
            "the take of input spent the deadline"
        );
        let _ = pump.service_due(now_ms, &mut |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::AppWake) {
                wakes += 1;
            }
        });
        assert_eq!(
            wakes, 1,
            "the service raised the deadline that came due once"
        );
        assert_eq!(actions.app_wake_deadline_ms(), None, "and spent it");
    }

    /// The pump's next due instant names the application layer's deadline: a driver that sleeps
    /// until it wakes for it. Turned red by a due instant that leaves the deadline out.
    #[test]
    fn the_pump_is_due_by_the_application_layers_deadline() {
        let (_hold, mut pump, actions, now_ms) = still_pump();
        hand_time(&mut pump, now_ms);
        actions.set_app_wake_deadline_ms(Some(now_ms + 5));
        assert_eq!(
            pump.due_ms(now_ms),
            Some(now_ms + 5),
            "the pump is due at the deadline it was given"
        );
    }

    /// Hand `pump`'s transport the time `now_ms` with no input, as a step's walk does: its timers
    /// read the link's due and hold it, which a reader of the due is told from then on.
    fn hand_time(pump: &mut SessionPump<Stopped, Rc<Recording>>, now_ms: u64) {
        let actions = pump.record.session.actions().clone();
        pump.record.transport.on_time(
            &mut pump.record.session.engine,
            &actions,
            now_ms,
            &mut |_event: IterationEvent<'_, '_>| {},
        );
    }

    /// A request from outside the loop is read as owed until the service takes it, however often
    /// it is read. Turned red by a read that takes the request, or by a service that leaves it.
    #[test]
    fn a_request_from_outside_the_loop_is_owed_until_the_service_takes_it() {
        let (_hold, mut pump, actions, now_ms) = still_pump();
        assert!(
            !pump.owes_out_of_band(),
            "CONTROL: nothing is asked of a new session"
        );
        actions.request_congestion_close();
        assert!(pump.owes_out_of_band(), "the request is owed");
        assert!(pump.owes_out_of_band(), "and still owed once read");
        let _ = pump.service_due(now_ms, &mut |_event: IterationEvent<'_, '_>| {});
        assert!(!pump.owes_out_of_band(), "the service took the request");
    }

    /// A stream whose peer closed it: the loop tells the session, which ends, and the pump stops
    /// on the next step. A link that is not gone raises nothing of the kind.
    ///
    /// The session is an acceptor's, whose machine is compiled only with the accept path: without
    /// it the role has no activation and a lost link ends nothing.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_that_is_gone_ends_its_session() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock);
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let link = Rc::new(Recording::default());
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: None,
        };
        let mut pump = SessionPump::try_new(runtime, link.clone(), actions, entropy, config)
            .expect("the heap has room");
        let mut lost = Vec::new();
        let mut record = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Poll(DriverLoopOutcome::LinkLost(cause)) = event {
                lost.push(*cause);
            }
        };
        assert_eq!(pump.step(&mut record), None);
        link.gone.set(Some(LostCause::PeerClosed));
        assert_eq!(
            pump.step(&mut record),
            None,
            "the step that tells the session"
        );
        assert_eq!(pump.step(&mut record), Some(DriverOutcome::Terminated));
        assert_eq!(
            lost,
            vec![LostCause::PeerClosed],
            "told once, with its cause"
        );
    }

    /// A test's Router maker: it counts its runs and builds a Router that stages its own chains.
    #[cfg(feature = "reassembly")]
    struct CountedRouter {
        made: Rc<core::cell::Cell<u32>>,
        policy: wz_session_core::policy::SessionPolicy,
    }

    #[cfg(feature = "reassembly")]
    impl MakeRouter<crate::reassembly_rx::CoopReassembly> for CountedRouter {
        fn make_in(
            self,
            place: &mut MaybeUninit<crate::reassembly_rx::CoopReassembly>,
        ) -> &mut crate::reassembly_rx::CoopReassembly {
            self.made.set(self.made.get() + 1);
            crate::reassembly_rx::CoopReassembly::init_in(
                place,
                crate::reassembly_rx::mcu_reassembly_config(&self.policy),
                wz_session_core::chain_staging::BuildsOwnStorage::new(),
            )
        }
    }

    /// The event sink of a test's session, a type that can be named.
    #[cfg(feature = "reassembly")]
    fn ignore(_event: IterationEvent<'_, '_>) {}

    /// A session spawned over a Router its maker writes in the pump: the maker runs once, when the
    /// task first runs and not before; the pump it was written in steps its link; and the pump,
    /// with the handle to the session it holds, goes with its task when the task is dropped.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_session_spawned_over_a_router_made_in_place_runs_and_goes_with_its_task() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock);
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let link = Rc::new(Recording::default());
        let made = Rc::new(core::cell::Cell::new(0u32));
        let before = Rc::strong_count(&link);
        let task = spawn_session_with_router(
            &local,
            PumpFields {
                link: Rc::clone(&link),
                actions: actions.clone(),
                entropy,
                config: SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: None,
                },
            },
            CountedRouter {
                made: Rc::clone(&made),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
            },
            ignore as fn(IterationEvent<'_, '_>),
        )
        .expect("a grown table takes every task");
        assert_eq!(made.get(), 0, "nothing is built before the task runs");
        local.run_until_idle();
        assert_eq!(
            made.get(),
            1,
            "the Router is made once, when the task first runs"
        );
        assert!(
            !link.budgets.borrow().is_empty(),
            "the pump built in the task stepped its link"
        );
        let running = Rc::strong_count(&link);
        assert!(running > before, "the pump holds its link");
        task.abort();
        local.run_until_idle();
        assert_eq!(made.get(), 1, "a dropped task makes nothing more");
        assert!(
            Rc::strong_count(&link) < running,
            "the pump, and the link it held, went with its task"
        );
    }

    /// A link's record placed with no task builds its Router once, as it is placed, and is stepped
    /// by its holder through the parts of a step, with no runtime of its own; the holder drops it
    /// in its place, and the handle to the session it held goes with it. Turned red by a placed
    /// record that builds no Router, or whose drop keeps the handle.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_session_placed_with_no_task_is_stepped_by_its_holder_and_dropped_in_its_place() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let link = Rc::new(Recording::default());
        let made = Rc::new(core::cell::Cell::new(0u32));
        let before = Rc::strong_count(&link);
        let now_ms = clock.now_monotonic_ms();
        let peer = actions.new_peer();
        let mut place = alloc::boxed::Box::new(MaybeUninit::uninit());
        let router = CountedRouter {
            made: Rc::clone(&made),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
        };
        let pump = LinkRecord::with_router_in(
            &mut *place,
            PumpFields {
                link: Rc::clone(&link),
                actions: actions.clone(),
                entropy,
                config: SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: None,
                },
            },
            |place| router.make_in(place),
        )
        .expect("the maker builds the Router in its place");
        assert_eq!(
            made.get(),
            1,
            "the Router is made once, as the pump is placed"
        );
        pump.begin(SessionRole::Acceptor);
        let _ = pump.service_due(now_ms, &mut |_event: IterationEvent<'_, '_>| {});
        assert!(
            !link.budgets.borrow().is_empty(),
            "the holder's service stepped the link"
        );
        assert_eq!(
            pump.take_input_now(
                &peer,
                now_ms,
                false,
                &mut TakeRest::default(),
                &mut |_event: IterationEvent<'_, '_>| {}
            ),
            TakeEnd::Nothing,
            "a link with nothing gave a unit"
        );
        let running = Rc::strong_count(&link);
        assert!(running > before, "the pump holds its link");
        // SAFETY: the record was written in the place by `LinkRecord::with_router_in`, and the
        // borrow of it it handed back is not used again.
        unsafe { place.assume_init_drop() };
        assert!(
            Rc::strong_count(&link) < running,
            "the pump, and the link it held, went with its place"
        );
        assert_eq!(made.get(), 1, "a dropped pump makes nothing more");
    }

    /// A session over the Router its session lends it reads its link inside the lend alone: a
    /// pass of its task outside the lend steps the link and asks it for nothing, which leaves the
    /// link's input with the link, and a pass inside the lend asks it. The CONTROL is the step of
    /// the link in the pass outside the lend.
    #[cfg(all(feature = "reassembly", not(feature = "session-slot")))]
    #[test]
    fn a_session_over_a_lent_router_reads_its_link_inside_the_lend_alone() {
        use wz_session_core::unicast_rx::RouterLend;
        type Router = crate::reassembly_rx::CoopReassembly;
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock);
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let link = Rc::new(Recording::default());
        let lend = RouterLend::<Router>::new();
        let mut router = crate::reassembly_rx::mcu_reassembly(
            &wz_session_core::policy::SessionPolicy::defaults(),
        );
        let task = spawn_session_with_router(
            &local,
            PumpFields {
                link: Rc::clone(&link),
                actions,
                entropy,
                config: SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: None,
                },
            },
            lend.clone(),
            ignore as fn(IterationEvent<'_, '_>),
        )
        .expect("a grown table takes every task");
        local.run_until_idle();
        assert!(
            !link.budgets.borrow().is_empty(),
            "CONTROL: the pass stepped the link"
        );
        assert_eq!(
            link.reads.get(),
            0,
            "outside the lend the link is asked nothing"
        );
        lend.lend_for(&mut router, || local.run_until_idle());
        assert!(link.reads.get() > 0, "inside the lend the link is asked");
        task.abort();
        local.run_until_idle();
    }

    /// The bytes of a session's task are a constant of its types: a runtime reserved with cells of
    /// exactly that size hosts the session, and one with a byte less refuses it, counted, without
    /// running its maker.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_runtime_reserved_with_a_session_tasks_bytes_hosts_the_session_and_one_byte_less_does_not()
    {
        type Link = Rc<Recording>;
        type Router = crate::reassembly_rx::CoopReassembly;
        type Sink = fn(IterationEvent<'_, '_>);
        let bytes = router_session_task_bytes::<
            Stopped,
            Link,
            Router,
            CountedRouter,
            Sink,
            crate::sync::Shared,
            dyn BoxedLinkDriver,
        >();
        for (cell, fits) in [(bytes, true), (bytes - 1, false)] {
            let runtime = CoopRuntime::try_reserved(
                Stopped,
                crate::RuntimeRows {
                    tasks: 1,
                    task_bytes: cell,
                    timers: 0,
                },
            )
            .expect("the heap has room");
            let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let (actions, _hold, _key) = held(Null, clock);
            let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
            let made = Rc::new(core::cell::Cell::new(0u32));
            let spawned = spawn_session_with_router(
                &local,
                PumpFields {
                    link: Rc::new(Recording::default()),
                    actions,
                    entropy,
                    config: SessionDriveConfig {
                        timeouts: SessionTimeouts::from_build(),
                        role: SessionRole::Acceptor,
                        max_iters: None,
                    },
                },
                CountedRouter {
                    made: Rc::clone(&made),
                    policy: wz_session_core::policy::SessionPolicy::defaults(),
                },
                ignore as Sink,
            );
            local.run_until_idle();
            assert_eq!(made.get(), u32::from(fits), "a refused task makes nothing");
            assert_eq!(runtime.task_refusals().too_large, u32::from(!fits));
            match spawned {
                Ok(task) => {
                    assert!(
                        fits,
                        "a cell of {cell} bytes, too small, hosted the session"
                    );
                    assert!(!task.is_finished(), "the session runs in its cell");
                    task.abort();
                    local.run_until_idle();
                }
                Err(why) => {
                    assert!(
                        !fits,
                        "a cell of {cell} bytes, which fits, refused the session"
                    );
                    assert_eq!(why, wz_runtime_core::error::SpawnRefusal::TooLarge);
                }
            }
        }
    }

    /// A session refused a cell lets go of what it was handed, unmade: its maker is not run and
    /// goes with the refusal, and so does the handle to its session the fields held. Turned red by
    /// a spawn that writes the task's parts before it has a cell, or keeps them past a refusal.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_session_refused_a_cell_lets_go_of_what_it_was_handed() {
        type Sink = fn(IterationEvent<'_, '_>);
        let runtime = CoopRuntime::try_reserved(
            Stopped,
            crate::RuntimeRows {
                tasks: 0,
                task_bytes: 64,
                timers: 0,
            },
        )
        .expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        // A runtime of no task holds no session's gate: the actions are held over another's.
        let other = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let (actions, _hold, _key) = held(Null, CoopTime::new(&other));
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let made = Rc::new(core::cell::Cell::new(0u32));
        let link = Rc::new(Recording::default());
        let before = Rc::strong_count(&link);
        let refused = spawn_session_with_router(
            &local,
            PumpFields {
                link: Rc::clone(&link),
                actions: actions.clone(),
                entropy,
                config: SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: None,
                },
            },
            CountedRouter {
                made: Rc::clone(&made),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
            },
            ignore as Sink,
        );
        assert!(refused.is_err(), "a table of no cells hosts no session");
        assert_eq!(made.get(), 0, "the maker never ran");
        assert_eq!(
            Rc::strong_count(&made),
            1,
            "the maker went with the refusal"
        );
        assert_eq!(
            Rc::strong_count(&link),
            before,
            "the fields, and the link they held, went with it"
        );
    }

    /// A session on a runtime reserved when it opens: the session's task on a local set, its pump
    /// holding a handle of the runtime. Letting go of every
    /// handle outside the table lets go of the runtime, and its clock with it: the table keeps no
    /// task past its set, so a task's handle does not keep the runtime that keeps the task.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_reserved_runtime_whose_session_task_holds_it_is_let_go_with_its_local_set() {
        use core::sync::atomic::{AtomicU32, Ordering};
        static RELEASED: AtomicU32 = AtomicU32::new(0);
        /// A clock that counts its drops: the runtime that holds it is gone when it is.
        struct Released;
        impl ClockSource for Released {
            fn now_us(&self) -> u64 {
                1_000_000
            }
        }
        impl Drop for Released {
            fn drop(&mut self) {
                RELEASED.fetch_add(1, Ordering::SeqCst);
            }
        }
        type Link = Rc<Recording>;
        type Router = crate::reassembly_rx::CoopReassembly;
        type Sink = fn(IterationEvent<'_, '_>);
        let task_bytes = router_session_task_bytes::<
            Released,
            Link,
            Router,
            CountedRouter,
            Sink,
            crate::sync::Shared,
            dyn BoxedLinkDriver,
        >();
        let runtime = CoopRuntime::try_reserved(
            Released,
            crate::RuntimeRows {
                tasks: 1,
                task_bytes,
                timers: 1,
            },
        )
        .expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, hold, _key) = held(Null, clock);
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let task = spawn_session_with_router(
            &local,
            PumpFields {
                link: Rc::new(Recording::default()),
                actions,
                entropy,
                config: SessionDriveConfig {
                    timeouts: SessionTimeouts::from_build(),
                    role: SessionRole::Acceptor,
                    max_iters: None,
                },
            },
            CountedRouter {
                made: Rc::new(core::cell::Cell::new(0u32)),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
            },
            ignore as Sink,
        )
        .expect("the cell reserved for the session");
        local.run_until_idle();
        assert!(!task.is_finished(), "the session runs");
        // The link's hold keeps the cell the session's actions lie in, whose clock holds the
        // runtime: it goes with the task, as the task that owns its link's hold lets it go.
        drop((task, hold));
        drop(runtime);
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            0,
            "the local set still holds the runtime"
        );
        drop(local);
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            1,
            "the runtime went with the set its session's task was on, though the task held it"
        );
    }

    #[test]
    fn the_application_layers_deadline_bounds_what_the_link_may_wait() {
        // An idle acceptor with no peer has no deadline of its own nearer than its handshake's.
        let free = waited(None);
        let bounded = waited(Some(7));
        assert!(
            bounded <= 7_000,
            "a deadline 7 ms away allows at most 7,000 us, and the link was told {bounded}"
        );
        assert!(
            free > 7_000,
            "without the layer's deadline the same session may wait longer, and was told {free}"
        );
        // A deadline that is now is a wait of nothing.
        assert_eq!(waited(Some(0)), 0);
    }

    /// A clock the test moves.
    struct Moving(alloc::sync::Arc<core::sync::atomic::AtomicU64>);
    impl ClockSource for Moving {
        fn now_us(&self) -> u64 {
            self.0.load(core::sync::atomic::Ordering::SeqCst)
        }
    }

    /// What the second step of an acceptor pump tells its link it may wait, its clock moved
    /// `moved_us` after the first: with the application layer's deadline `in_ms` stated at the
    /// first step's reading, and a timer of the runtime `timer_ms` away registered then.
    fn waited_moved(in_ms: Option<u64>, timer_ms: Option<u64>, moved_us: u64) -> u64 {
        use core::sync::atomic::{AtomicU64, Ordering};
        let now_us = alloc::sync::Arc::new(AtomicU64::new(1_000_000));
        let runtime = CoopRuntime::try_new(Moving(alloc::sync::Arc::clone(&now_us)))
            .expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let timers = clock.clone();
        let (actions, _hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let now_ms = clock.now_monotonic_ms();
        let link = Rc::new(Recording::default());
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: None,
        };
        let mut pump =
            SessionPump::try_new(runtime, link.clone(), actions.clone(), entropy, config)
                .expect("the heap has room");
        let mut sleep = core::pin::pin!(timers.sleep(timer_ms.unwrap_or(u64::MAX / 1000)));
        if timer_ms.is_some() {
            let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
            assert!(
                core::future::Future::poll(sleep.as_mut(), &mut cx).is_pending(),
                "CONTROL: the timer stands in the runtime's queue"
            );
        }
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        actions.set_app_wake_deadline_ms(in_ms.map(|ms| now_ms + ms));
        now_us.fetch_add(moved_us, Ordering::SeqCst);
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        let waited = *link.budgets.borrow().last().expect("the link was serviced");
        waited
    }

    /// A deadline of the application layer read half a millisecond after it was stated is that
    /// much nearer: the link is told the time left to the microsecond, so its wait ends at the
    /// deadline and not half a millisecond after it. Turned red by a wait read off the session's
    /// millisecond clock, which tells the link a whole 2.
    #[test]
    fn the_links_wait_ends_at_a_deadline_read_off_a_whole_millisecond() {
        assert_eq!(waited_moved(Some(2), None, 500), 1_500);
    }

    /// A timer of the runtime is told to the link as the time left to it, in microseconds:
    /// rounding it up to the millisecond ends the wait after the timer is due. Turned red by a
    /// wait that rounds the timer's time up to a whole millisecond, which tells the link 3.
    #[test]
    fn the_links_wait_ends_at_a_timer_of_the_runtime_read_off_a_whole_millisecond() {
        assert_eq!(waited_moved(None, Some(3), 500), 2_500);
    }

    /// The session machine the pump makes takes every event a path of the receive, the timers or
    /// the loop tells it through the runtime's one body of the machine (`Engine::process_event`):
    /// the handshake's answers establish a dialled session, an event its state does not take leaves
    /// it where it is, a link failing under a session that owes its peer a Close closes it with
    /// EXPIRED staged where the session core writes that Close (`LEASE_EXPIRY_CLOSES`) and ends it
    /// as a lost link does elsewhere, and a machine that has ended takes nothing more. Turned red by
    /// `engine.initialize()` left out of `LinkSession::init_in`, whose machine is not running and
    /// refuses every event, and by `set_close_reason_expired` staging another reason.
    #[cfg(feature = "session-unicast-open")]
    #[test]
    fn the_session_machine_takes_its_events_through_the_one_body() {
        use wz_session_core::close_reason::{CloseReason, LEASE_EXPIRY_CLOSES};
        use wz_session_core::session_fsm_unicast::{
            SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
        };
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock);
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Initiator,
            max_iters: None,
        };
        let link = Rc::new(Recording::default());
        let mut pump = SessionPump::try_new(runtime, link, actions, entropy, config)
            .expect("the heap has room");
        let engine = &mut pump.record.session.engine;
        engine.process_event(E::InitAckReceived);
        engine.process_event(E::OpenAckReceived);
        assert!(
            engine.get_current_state() == S::Established,
            "the handshake's answers establish the dialled session"
        );
        engine.process_event(E::InitAckReceived);
        assert!(
            engine.get_current_state() == S::Established,
            "an event the state does not take leaves the machine where it is"
        );
        engine.process_event(E::LinkFailing);
        if LEASE_EXPIRY_CLOSES {
            assert!(
                engine.get_current_state() == S::Closing,
                "a failing link owed a Close closes the session"
            );
            assert_eq!(
                pump.record.session.actions().close_reason(),
                Some(CloseReason::Expired),
                "the transition's content ran: the close carries the lease's reason"
            );
            let engine = &mut pump.record.session.engine;
            engine.process_event(E::LinkLost);
            assert!(
                engine.is_in_final_state(),
                "a lost link ends the closing session"
            );
        } else {
            assert!(
                engine.is_in_final_state(),
                "a failing link ends the session as a lost link does"
            );
            assert_eq!(
                pump.record.session.actions().close_reason(),
                None,
                "with no reason staged"
            );
        }
        let engine = &mut pump.record.session.engine;
        engine.process_event(E::SessionClose);
        assert!(
            engine.is_in_final_state(),
            "a machine that has ended takes nothing more"
        );
    }

    /// A session whose machine finished is due at once, whatever its transport's timers say: the
    /// service that ends it is all it owes, and a step that finished it by what it took served
    /// nothing. CONTROL: the established session it was is not due at that instant. Turned red by a
    /// `LinkSession::due_ms` that reads the transport's timers alone, which a finished session's
    /// leave at no time.
    #[cfg(feature = "session-unicast-open")]
    #[test]
    fn a_finished_session_is_due_at_once() {
        use wz_session_core::session_fsm_unicast::SessionFsmUnicastEvent as E;
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let now_ms = clock.now_monotonic_ms();
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Initiator,
            max_iters: None,
        };
        let link = Rc::new(Recording::default());
        let mut pump = SessionPump::try_new(runtime, link, actions, entropy, config)
            .expect("the heap has room");
        let engine = &mut pump.record.session.engine;
        engine.process_event(E::InitAckReceived);
        engine.process_event(E::OpenAckReceived);
        hand_time(&mut pump, now_ms);
        assert_ne!(
            pump.due_ms(now_ms),
            Some(now_ms),
            "CONTROL: the established session, its due read, is not due at once"
        );
        let engine = &mut pump.record.session.engine;
        engine.process_event(E::LinkLost);
        assert!(engine.is_in_final_state(), "CONTROL: the machine finished");
        assert_eq!(
            pump.due_ms(now_ms),
            Some(now_ms),
            "the finished session is due at once"
        );
    }

    /// An acceptor's pump over the test's link, the session's clock reading when it was made, and
    /// the hold that owns the session's sink, kept for as long as the pump steps.
    fn acceptor() -> (HeldNull, SessionPump<Stopped, Rc<Recording>>, u64) {
        acceptor_over(Rc::new(Recording::default()))
    }

    /// [`acceptor`] over `link`, as the test made it.
    fn acceptor_over(link: Rc<Recording>) -> (HeldNull, SessionPump<Stopped, Rc<Recording>>, u64) {
        pump_over(link, SessionRole::Acceptor)
    }

    /// A pump of `role` over `link`, as the test made it.
    fn pump_over(
        link: Rc<Recording>,
        role: SessionRole,
    ) -> (HeldNull, SessionPump<Stopped, Rc<Recording>>, u64) {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, hold, _key) = held(Null, clock.clone());
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let now_ms = clock.now_monotonic_ms();
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role,
            max_iters: None,
        };
        // The hold first, so a caller's bindings let the pump go before the actions it holds.
        (
            hold,
            SessionPump::try_new(runtime, link, actions, entropy, config)
                .expect("the heap has room"),
            now_ms,
        )
    }

    /// An initiator over a link not yet made waits in its link's opening and sends no InitSyn,
    /// leaves it at the step after which the link says it is made, and one over a link made from
    /// the start leaves it as its pump is made (the CONTROL). Turned red by an activation that
    /// raises `link.opened` whatever the link says, or a step that never asks it
    /// (`leave_link_opening`).
    #[cfg(feature = "dtls")]
    #[test]
    fn an_initiator_opens_once_its_link_says_it_is_made() {
        use wz_session_core::session_fsm_unicast::SessionFsmUnicastState as S;
        let (_hold, pump, _now_ms) =
            pump_over(Rc::new(Recording::default()), SessionRole::Initiator);
        assert!(
            pump.record.session.engine.get_current_state() == S::SentInitSyn,
            "CONTROL"
        );

        let link = Rc::new(Recording::default());
        link.sealed.set(Some(Ok(false)));
        let (_hold, mut pump, now_ms) = pump_over(link.clone(), SessionRole::Initiator);
        let mut sink = |_event: IterationEvent<'_, '_>| {};
        assert!(pump.record.session.engine.get_current_state() == S::LinkOpening);
        assert!(pump.service_due(now_ms, &mut sink).is_none());
        assert!(
            pump.record.session.engine.get_current_state() == S::LinkOpening,
            "a step while the link is being made"
        );
        link.sealed.set(Some(Ok(true)));
        assert!(pump.service_due(now_ms, &mut sink).is_none());
        assert!(pump.record.session.engine.get_current_state() == S::SentInitSyn);
    }

    /// An initiator whose link failed to be made ends, and one whose link is never made is given
    /// up at its opening's deadline and not before. Turned red by a failure read as a link under
    /// way, one whose cause is dropped, or an opening with no deadline.
    #[cfg(feature = "dtls")]
    #[test]
    fn an_initiator_whose_link_is_not_made_ends() {
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        use wz_session_core::session_fsm_unicast::SessionFsmUnicastState as S;
        use wz_session_core::transport_refusal::HandshakeLoss;
        let link = Rc::new(Recording::default());
        let refused = LinkCause::new(LinkCauseKind::Secure, -7);
        link.sealed.set(Some(Err(LostCause::Stated(refused))));
        let (_hold, mut pump, now_ms) = pump_over(link, SessionRole::Initiator);
        let mut sink = |_event: IterationEvent<'_, '_>| {};
        assert!(matches!(
            pump.service_due(now_ms, &mut sink),
            Some(DriverOutcome::Terminated)
        ));
        // A build that tells why a call failed keeps why the link was not made; no message of the
        // session's was answered either way.
        let actions = pump.record.session.actions();
        if LostCause::of_channel(-7).link_cause().kind == LinkCauseKind::Secure {
            assert_eq!(actions.end_cause(), refused);
            assert_eq!(actions.handshake_loss(), Some(HandshakeLoss::Unanswered));
        } else {
            assert_eq!(actions.end_cause(), LinkCause::UNSTATED);
        }

        let link = Rc::new(Recording::default());
        link.sealed.set(Some(Ok(false)));
        let (_hold, mut pump, now_ms) = pump_over(link, SessionRole::Initiator);
        let window = wz_session_core::session_timeouts::handshake_deadline_for(
            S::LinkOpening,
            &SessionTimeouts::from_build(),
        )
        .expect("a link's opening has a bound")
        .deadline_ms;
        hand_time(&mut pump, now_ms);
        hand_time(&mut pump, now_ms + window);
        assert!(pump.record.session.engine.get_current_state() == S::LinkOpening);
        hand_time(&mut pump, now_ms + 1 + window);
        assert!(
            pump.record.session.engine.get_current_state() != S::LinkOpening,
            "given up at the deadline"
        );
    }

    /// While an initiator waits for its link to be made, the link's own timer bounds when the
    /// session is next due; once the link is made it bounds nothing. Turned red by a due that
    /// leaves the link's timer out (`LinkSession::opening_due_ms`), or reads it after the opening.
    #[cfg(feature = "dtls")]
    #[test]
    fn a_link_being_made_is_due_at_its_own_timer() {
        let link = Rc::new(Recording::default());
        link.sealed.set(Some(Ok(false)));
        let (_hold, mut pump, now_ms) = pump_over(link.clone(), SessionRole::Initiator);
        let session = pump.due_ms(now_ms);
        assert!(
            !matches!(session, Some(due) if due <= now_ms + 40),
            "the session's own due is later"
        );
        link.step_due_ms.set(Some(40));
        assert_eq!(pump.due_ms(now_ms), Some(now_ms + 40));
        link.sealed.set(Some(Ok(true)));
        let mut sink = |_event: IterationEvent<'_, '_>| {};
        assert!(pump.service_due(now_ms, &mut sink).is_none());
        let timed = pump.due_ms(now_ms);
        link.step_due_ms.set(None);
        assert_eq!(
            timed,
            pump.due_ms(now_ms),
            "a made link's timer is the link's own"
        );
    }

    /// The session's timers name the nearest of its deadlines: the application layer's when it is
    /// nearer than any of the transport's, and with none stated nothing that near.
    #[test]
    fn the_session_timers_name_the_nearest_deadline() {
        let (_hold, mut pump, now_ms) = acceptor();
        hand_time(&mut pump, now_ms);
        let unprompted =
            wz_session_core::transport_timers::due_ms(pump.record.session.actions(), now_ms);
        assert!(
            !unprompted.is_some_and(|due| due <= now_ms + 3),
            "an idle session has nothing due within 3 ms, and named {unprompted:?}"
        );
        pump.record
            .session
            .actions()
            .set_app_wake_deadline_ms(Some(now_ms + 3));
        assert_eq!(
            wz_session_core::transport_timers::due_ms(pump.record.session.actions(), now_ms),
            Some(now_ms + 3)
        );
    }

    /// A link's first wait is for its session's first deadline, read where the link's due lies,
    /// and not a wait of nothing that only has a turn read the due: an activated acceptor's link
    /// waits for its handshake's bound from its first step. Turned red by a wait read from a due
    /// word no turn has read yet, which waits for nothing.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_links_first_wait_is_for_its_sessions_first_deadline() {
        let link = Rc::new(Recording::default());
        let (_hold, mut pump, _now_ms) = acceptor_over(link.clone());
        let window = wz_session_core::session_timeouts::handshake_deadline_for(
            pump.record.session.engine.get_current_state(),
            &SessionTimeouts::from_build(),
        )
        .expect("an activated acceptor waits on its handshake's bound")
        .deadline_ms;
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        let first = link.budgets.borrow().first().copied();
        assert!(
            first.is_some_and(|us| us > 0 && us <= (window + 1) * 1000),
            "the first wait is bounded by the handshake's {window} ms, and was {first:?}"
        );
    }

    /// A driver that holds the pump and serves what is due ([`SessionPump::service_due`]) does the
    /// waiting itself, so its link is told to wait for nothing however far the session's next due
    /// lies. CONTROL: the step of a loop that waits in its link is given the time until that due.
    /// Turned red by a service that gives the link the session's due to wait for.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_driver_that_serves_what_is_due_has_its_link_wait_for_nothing() {
        let link = Rc::new(Recording::default());
        let (_hold, mut pump, now_ms) = acceptor_over(link.clone());
        let _ = pump.service_due(now_ms, &mut |_event: IterationEvent<'_, '_>| {});
        let _ = pump.service_due(now_ms, &mut |_event: IterationEvent<'_, '_>| {});
        assert_eq!(*link.budgets.borrow(), [0, 0], "the driver is the wait");
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        assert!(
            link.budgets.borrow().last().is_some_and(|us| *us > 0),
            "CONTROL: the loop's step waits in its link"
        );
    }

    /// A timer of the runtime is no due of the session: serving the session fires none, so a
    /// driver woken for one would be woken again at once for as long as nothing runs the runtime.
    /// It bounds the wait of a loop that waits in its link, which holds the runtime up. Turned red
    /// by a `LinkSession::due_ms` that names the runtime's timer, and by a wait that leaves it out.
    #[test]
    fn a_timer_of_the_runtime_bounds_the_links_wait_and_is_no_due_of_the_session() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let timers = clock.clone();
        let mut sleep = core::pin::pin!(timers.sleep(3));
        let link = Rc::new(Recording::default());
        let (actions, _hold, _key) = held(Null, clock.clone());
        let now_ms = clock.now_monotonic_ms();
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Acceptor,
            max_iters: None,
        };
        let entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let mut pump = SessionPump::try_new(runtime, link.clone(), actions, entropy, config)
            .expect("the heap has room");
        hand_time(&mut pump, now_ms);
        let alone = pump.due_ms(now_ms);
        let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
        assert!(
            core::future::Future::poll(sleep.as_mut(), &mut cx).is_pending(),
            "CONTROL: the timer stands in the runtime's queue"
        );
        assert_eq!(pump.due_ms(now_ms), alone, "the session is due as it was");
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        assert_eq!(
            link.budgets.borrow().last().copied(),
            Some(3_000),
            "the link's wait ends as the timer falls due"
        );
    }

    /// An initiator's session built has said nothing: its InitSyn leaves as its owner begins it, or
    /// under `session-slot` at the first step after. Turned red by a making that steps the machine
    /// into its role, and by a `begin` that leaves it out of it.
    #[test]
    fn a_session_says_nothing_until_it_is_begun() {
        use wz_session_core::session_fsm_unicast::SessionFsmUnicastState as S;
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock);
        let mut place = MaybeUninit::<LinkSession<Stopped, Rc<Recording>>>::uninit();
        let session = LinkSession::init_in(
            &mut place,
            Rc::new(Recording::default()),
            actions,
            SessionEntropy::try_new(Counting(0)).expect("the heap has room"),
        );
        assert!(session.engine.get_current_state() == S::Init, "built");
        session.begin(SessionRole::Initiator);
        #[cfg(feature = "session-slot")]
        {
            assert!(session.engine.get_current_state() == S::Init, "not stepped");
            let mut sink = |_event: IterationEvent<'_, '_>| {};
            assert!(matches!(session.open_step(None, &mut sink), Opened::Ready));
        }
        assert!(
            session.engine.get_current_state() == S::SentInitSyn,
            "begun"
        );
    }

    /// A session stepped with a transport its owner keeps is due as that transport's timers hold
    /// its link's due: read in place where no turn read it yet, so not at once, then at the
    /// application layer's deadline its actions hold, the nearer. Turned red by a
    /// `LinkSession::due_ms` that leaves the link's word out, or that is due at once for a word
    /// no turn read, a wait spent on nothing.
    #[test]
    fn a_session_stepped_with_its_owners_transport_is_due_as_its_turn_held() {
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, _hold, _key) = held(Null, clock.clone());
        let now_ms = clock.now_monotonic_ms();
        let mut session_place = MaybeUninit::<LinkSession<Stopped, Rc<Recording>>>::uninit();
        let session = LinkSession::init_in(
            &mut session_place,
            Rc::new(Recording::default()),
            actions,
            SessionEntropy::try_new(Counting(0)).expect("the heap has room"),
        );
        session.begin(SessionRole::Acceptor);
        let mut transport_place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport = UnicastTransport::init_in(
            &mut transport_place,
            SessionTimeouts::from_build(),
            |slot| slot.write(()),
        )
        .expect("built");
        assert_ne!(
            session.due_ms(transport, now_ms),
            Some(now_ms),
            "not due at once where no turn read the link's due yet: the due is read in place"
        );
        let actions = session.actions().clone();
        transport.on_time(
            &mut session.engine,
            &actions,
            now_ms,
            &mut |_event: IterationEvent<'_, '_>| {},
        );
        assert_ne!(
            session.due_ms(transport, now_ms),
            Some(now_ms + 3),
            "nothing of the session's is due at that instant yet"
        );
        session.actions().set_app_wake_deadline_ms(Some(now_ms + 3));
        assert_eq!(
            session.due_ms(transport, now_ms),
            Some(now_ms + 3),
            "the application layer's deadline, nearer than what the turn held"
        );
    }

    /// A link that ends at its peer's expiry makes its session due then: the nearest deadline the
    /// pump names and the longest wait it allows its link are what the link says is left, and the
    /// link is asked again only once that has run out, never trusted for longer than
    /// `EXPIRY_LOOK_MAX_MS`; one that stops saying ends at no date from then on. CONTROL: the
    /// same session over a link that ends at no date, asked once when it was made, has nothing
    /// due that near. Turned red by a `due_ms` or a `wake_budget_ms` that leaves the expiry out,
    /// by an `expiry_due_ms` that asks the link at every reading or looks no sooner than the
    /// date, and by an `init_in` that asks a link nothing.
    #[cfg(feature = "link-expiry")]
    #[test]
    fn a_link_that_ends_at_its_peers_expiry_is_due_then_and_asked_no_sooner() {
        let plain = Rc::new(Recording::default());
        let (_hold, mut control, now_ms) = acceptor_over(plain.clone());
        hand_time(&mut control, now_ms);
        assert!(
            !control
                .due_ms(now_ms)
                .is_some_and(|due_ms| due_ms <= now_ms + 5),
            "CONTROL: a link that ends at no date is not due within 5 ms"
        );
        let _ = control.step(&mut |_event: IterationEvent<'_, '_>| {});
        assert!(
            plain.budgets.borrow().last().is_some_and(|&us| us > 5_000),
            "CONTROL: and may wait longer than 5 ms"
        );
        assert_eq!(
            plain.expiry_asks.get(),
            1,
            "CONTROL: asked once, when its session was made"
        );

        let link = Rc::new(Recording::default());
        link.expiry_left_ms.set(Some(5));
        let (_hold, mut pump, now_ms) = acceptor_over(link.clone());
        hand_time(&mut pump, now_ms);
        assert_eq!(pump.due_ms(now_ms), Some(now_ms + 5));
        let asks = link.expiry_asks.get();
        // The date its host's clock moved away is not seen before the look.
        link.expiry_left_ms.set(Some(700_000));
        assert_eq!(pump.due_ms(now_ms + 4), Some(now_ms + 5));
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        assert_eq!(
            link.budgets.borrow().last().copied(),
            Some(5_000),
            "the link may wait until the look and no longer"
        );
        assert_eq!(link.expiry_asks.get(), asks, "not asked before the look");
        assert_eq!(
            pump.record.session.expiry_due_ms(now_ms + 5),
            Some(now_ms + 5 + EXPIRY_LOOK_MAX_MS),
            "asked at the look, and trusted no longer than the bound"
        );
        assert_eq!(link.expiry_asks.get(), asks + 1);

        link.expiry_left_ms.set(None);
        let later_ms = now_ms + 5 + EXPIRY_LOOK_MAX_MS;
        assert_eq!(pump.record.session.expiry_due_ms(later_ms), None);
        link.expiry_left_ms.set(Some(0));
        assert_eq!(
            pump.record.session.expiry_due_ms(later_ms + 1),
            None,
            "a link that stopped saying is asked no more"
        );
    }

    /// A link whose peer's chain has expired is lost to its session at the service that finds it
    /// so, with that cause and once, and the session ends at the next; no time is handed to a
    /// session told so. CONTROL: the service a millisecond before the expiry, which leaves the
    /// session standing. Turned red by a `service_due` that does not judge the expiry, one that
    /// judges it early, and a `lose_expired` that tells the session again or under another cause.
    #[cfg(all(feature = "link-expiry", feature = "session-unicast-accept"))]
    #[test]
    fn a_link_whose_peers_chain_expired_is_lost_once_with_that_cause() {
        let link = Rc::new(Recording::default());
        link.expiry_left_ms.set(Some(5));
        let (_hold, mut pump, now_ms) = acceptor_over(link.clone());
        hand_time(&mut pump, now_ms);
        assert_eq!(pump.due_ms(now_ms), Some(now_ms + 5));
        let mut lost = Vec::new();
        let mut record = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Poll(DriverLoopOutcome::LinkLost(cause)) = event {
                lost.push(*cause);
            }
        };
        assert_eq!(pump.service_due(now_ms + 4, &mut record), None);
        assert!(
            !pump.record.session.engine.is_in_final_state(),
            "CONTROL: the session stands a millisecond before the expiry"
        );
        link.expiry_left_ms.set(Some(0));
        assert_eq!(
            pump.service_due(now_ms + 5, &mut record),
            None,
            "the service that tells the session"
        );
        assert!(pump.record.session.engine.is_in_final_state());
        assert_eq!(pump.record.session.expiry_due_ms(now_ms + 6), None);
        assert_eq!(
            pump.service_due(now_ms + 6, &mut record),
            Some(DriverOutcome::Terminated)
        );
        assert_eq!(
            lost,
            vec![LostCause::CertificateExpired],
            "told once, with its cause"
        );
    }

    /// A session stepped by its own loop ends a link whose peer's chain has expired in the walk
    /// of the step that finds it so, as the service of a session its owner steps does. CONTROL:
    /// the first step, before the expiry, which ends nothing. Turned red by a walk whose
    /// bookkeeping (`PumpRx::serve`) does not judge the expiry.
    #[cfg(all(feature = "link-expiry", feature = "session-unicast-accept"))]
    #[test]
    fn a_step_ends_a_link_whose_peers_chain_expired() {
        let link = Rc::new(Recording::default());
        link.expiry_left_ms.set(Some(0));
        let (_hold, mut pump, _now_ms) = acceptor_over(link);
        // The session's clock stands still, so the look is moved by hand: out of reach first, as
        // a date ahead is, then to an instant that has come.
        pump.record.session.expiry_look_ms = Some(u64::MAX);
        let mut lost = Vec::new();
        let mut record = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Poll(DriverLoopOutcome::LinkLost(cause)) = event {
                lost.push(*cause);
            }
        };
        assert_eq!(pump.step(&mut record), None);
        assert!(
            !pump.record.session.engine.is_in_final_state(),
            "CONTROL: a step before the look ends nothing"
        );
        pump.record.session.expiry_look_ms = Some(0);
        assert_eq!(pump.step(&mut record), None, "the step that tells it");
        assert_eq!(pump.step(&mut record), Some(DriverOutcome::Terminated));
        assert_eq!(
            lost,
            vec![LostCause::CertificateExpired],
            "told once, with its cause"
        );
    }

    /// An acceptor's handshake bound is armed when its timers first see its state, counted from
    /// the end of the millisecond they saw it in, and its timeout moves the machine on once the
    /// bound has passed and not a millisecond before; the loop is told nothing of it, the machine
    /// is.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn the_session_timers_raise_the_handshake_timeout_at_its_deadline_and_not_before() {
        let (_hold, mut pump, now_ms) = acceptor();
        let state = pump.record.session.engine.get_current_state();
        let window = wz_session_core::session_timeouts::handshake_deadline_for(
            state,
            &SessionTimeouts::from_build(),
        )
        .expect("an activated acceptor waits on its handshake's bound")
        .deadline_ms;
        hand_time(&mut pump, now_ms);
        assert_eq!(
            wz_session_core::transport_timers::due_ms(pump.record.session.actions(), now_ms),
            Some(now_ms + 1 + window)
        );
        let actions = pump.record.session.actions().clone();
        let mut events = 0;
        let mut count = |_event: IterationEvent<'_, '_>| events += 1;
        pump.record.transport.on_time(
            &mut pump.record.session.engine,
            &actions,
            now_ms + window,
            &mut count,
        );
        assert!(
            pump.record.session.engine.get_current_state() == state,
            "not yet due: the machine is where it was"
        );
        pump.record.transport.on_time(
            &mut pump.record.session.engine,
            &actions,
            now_ms + 1 + window,
            &mut count,
        );
        assert!(
            pump.record.session.engine.get_current_state() != state,
            "due: the timeout moved the machine on"
        );
        assert_eq!(events, 0, "the handshake's timeout is the machine's event");
    }

    /// An established session whose peer sends without pause owes the peer its keep-alives as an
    /// idle one does: the peer leases this end on what it hears, and a receiver slower than its
    /// sender finds a unit waiting at every step.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "codec-keep-alive",
        feature = "session-unicast-open"
    ))]
    mod flooded {
        use alloc::rc::Rc;
        use alloc::sync::Arc;
        use alloc::vec::Vec;
        use core::cell::Cell;
        use core::sync::atomic::{AtomicU64, Ordering};

        use wz_session_core::driver_loop::{EventSink, IterationEvent};
        use wz_session_core::face_read::{FaceRead, FaceRx as _, ReadInput, TakeEnd, Walked};
        use wz_session_core::handshake_encode::encode_keep_alive;
        use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
        use wz_session_core::reliability::Reliability;
        use wz_session_core::session_fsm_unicast::{
            SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
        };
        use wz_session_core::session_timeouts::SessionTimeouts;

        use super::Counting;
        use crate::session_drive::{
            AfterUnit, HeldUnit, PumpRx, SessionDatagramLink, SessionDriveConfig, SessionPump,
            SessionRole, TakeRest, WalkedBy,
        };
        use crate::session_runtime::SessionEntropy;

        use super::held;
        use crate::time::{ClockSource, CoopTime};
        use crate::CoopRuntime;

        /// The clock's reading when the session is made, in microseconds.
        const START_US: u64 = 1_000_000;

        /// A clock the test moves.
        struct Moved(Arc<AtomicU64>);

        impl ClockSource for Moved {
            fn now_us(&self) -> u64 {
                self.0.load(Ordering::SeqCst)
            }
        }

        /// The peer's side of the link: when `flooding`, a KeepAlive of the peer's is waiting at
        /// every step, as a socket holds the backlog of a faster sender; otherwise nothing is.
        struct Peer {
            flooding: bool,
            taken: Cell<u32>,
            keep_alive: Vec<u8>,
        }

        impl SessionDatagramLink for Peer {
            fn service(&self) {}

            fn next_unit(&self) -> Option<HeldUnit> {
                if !self.flooding {
                    return None;
                }
                self.taken.set(self.taken.get() + 1);
                // SAFETY: the bytes are the link's, never written.
                Some(unsafe { HeldUnit::at(&self.keep_alive, 0) })
            }

            fn unit_over(&self, _unit: HeldUnit, _after: AfterUnit) -> bool {
                false
            }
        }

        /// A driver that counts the KeepAlives the session sends through it.
        struct KeepAlivesSent(Rc<Cell<u32>>);

        impl BoxedLinkDriver for KeepAlivesSent {
            fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                if bytes == encode_keep_alive() {
                    self.0.set(self.0.get() + 1);
                }
                LinkSendOutcome::Sent
            }
            fn open_blocking(&self) {}
            fn close(&self, _: wz_session_core::link::CloseWait) {}
        }

        /// Step a dialled session, brought to Established, once every `TICK_MS` of its clock up
        /// to `SPAN_MS`, short of its lease, its peer flooding it or silent; the instants of its
        /// clock, in milliseconds after it was established, at which it sent a KeepAlive.
        fn keepalives_sent(flooding: bool) -> Vec<u64> {
            const TICK_MS: u64 = 500;
            const SPAN_MS: u64 = 9_000;
            let now_us = Arc::new(AtomicU64::new(START_US));
            let runtime =
                CoopRuntime::try_new(Moved(Arc::clone(&now_us))).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let sent = Rc::new(Cell::new(0u32));
            let (actions, _hold, _key) = held(KeepAlivesSent(Rc::clone(&sent)), clock);
            assert!(
                actions.keepalive_interval_ms() + TICK_MS < SPAN_MS,
                "the span holds a keep-alive interval"
            );
            assert!(
                SPAN_MS < actions.adopted_lease_ms(),
                "the span ends inside the lease, so a silent peer leaves the session up"
            );
            let link = Rc::new(Peer {
                flooding,
                taken: Cell::new(0),
                keep_alive: encode_keep_alive().to_vec(),
            });
            let config = SessionDriveConfig {
                timeouts: SessionTimeouts::from_build(),
                role: SessionRole::Initiator,
                max_iters: None,
            };
            let mut pump = SessionPump::try_new(
                runtime,
                Rc::clone(&link),
                actions,
                SessionEntropy::try_new(Counting(0)).expect("the heap has room"),
                config,
            )
            .expect("the heap has room");
            pump.record.session.engine.process_event(E::InitAckReceived);
            pump.record.session.engine.process_event(E::OpenAckReceived);
            assert!(
                pump.record.session.engine.get_current_state() == S::Established,
                "the handshake's answers establish the dialled session"
            );
            let mut at = Vec::new();
            let mut steps = 0u32;
            let mut ms = 0;
            while ms <= SPAN_MS {
                now_us.store(START_US + ms * 1000, Ordering::SeqCst);
                let before = sent.get();
                assert_eq!(pump.step(&mut |_event: IterationEvent<'_, '_>| {}), None);
                steps += 1;
                if sent.get() > before {
                    at.push(ms);
                }
                ms += TICK_MS;
            }
            assert!(
                pump.record.session.engine.get_current_state() == S::Established,
                "the session is still up at the end of the span"
            );
            let taken = link.taken.get();
            assert_eq!(
                taken,
                if flooding { steps } else { 0 },
                "a flooded session takes a unit at every step, and a silent one none"
            );
            at
        }

        /// A link that holds some whole units, each a KeepAlive of the peer's, as a stream's buffer
        /// does.
        struct Whole {
            left: Cell<usize>,
            unit: Vec<u8>,
            /// The units held are handed to no receive now.
            shut: Cell<bool>,
            /// More of a unit that is not whole came at the last receive.
            part: Cell<bool>,
            /// How often the link was asked whether it holds input.
            asked: Cell<usize>,
            /// The pool the link reads into has no buffer for it.
            #[cfg(feature = "session-unicast-accept")]
            starved: Cell<bool>,
            /// A new source waits for the port the link shares a socket with.
            #[cfg(feature = "session-unicast-accept")]
            sourced: Cell<bool>,
        }

        impl Whole {
            fn of(units: usize) -> Rc<Self> {
                Self::of_unit(units, encode_keep_alive().to_vec())
            }

            /// Each unit held is `unit`.
            fn of_unit(units: usize, unit: Vec<u8>) -> Rc<Self> {
                Rc::new(Self {
                    left: Cell::new(units),
                    unit,
                    shut: Cell::new(false),
                    part: Cell::new(false),
                    asked: Cell::new(0),
                    #[cfg(feature = "session-unicast-accept")]
                    starved: Cell::new(false),
                    #[cfg(feature = "session-unicast-accept")]
                    sourced: Cell::new(false),
                })
            }
        }

        impl SessionDatagramLink for Whole {
            fn service(&self) {}

            fn next_unit(&self) -> Option<HeldUnit> {
                // SAFETY: the bytes are the link's, never written.
                (self.left.get() != 0 && !self.shut.get())
                    .then(|| unsafe { HeldUnit::at(&self.unit, 0) })
            }

            fn part_came(&self) -> bool {
                self.part.take()
            }

            #[cfg(feature = "hears-parts")]
            fn held_part(&self) -> Option<HeldUnit> {
                // SAFETY: as above.
                (!self.shut.get()).then(|| unsafe { HeldUnit::at(&self.unit, 0) })
            }

            fn holds_input(&self) -> bool {
                self.asked.set(self.asked.get() + 1);
                self.left.get() != 0
            }

            #[cfg(feature = "session-unicast-accept")]
            fn waits_for_buffer(&self) -> bool {
                self.starved.get() || self.sourced.get()
            }

            #[cfg(feature = "session-unicast-accept")]
            fn may_hold_unread(&self) -> bool {
                self.starved.get()
            }

            fn unit_over(&self, _unit: HeldUnit, after: AfterUnit) -> bool {
                if after != AfterUnit::Keep {
                    self.left.set(self.left.get() - 1);
                }
                self.left.get() != 0
            }
        }

        /// A sink that counts how often it is asked whether it reads on, and answers `on`.
        struct Asked {
            on: bool,
            asks: Cell<usize>,
        }

        impl EventSink for Asked {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn reads_on(&self) -> bool {
                self.asks.set(self.asks.get() + 1);
                self.on
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        /// A walk of an established session over a link holding `held_units` units, by a sink that
        /// answers `on`: how many units it took, how many the link holds still, and how often the
        /// sink was asked. Its end is what the link holds, the link not asked for it.
        fn taken(held_units: usize, on: bool) -> (usize, usize, usize) {
            let link = Whole::of(held_units);
            over(&link, |SessionPump { record, peer, .. }| {
                let mut sink = Asked {
                    on,
                    asks: Cell::new(0),
                };
                let mut read = FaceRead::over(PumpRx {
                    session: &mut record.session,
                    transport: &mut record.transport,
                    peer,
                    rest: TakeRest::default(),
                });
                let walked = read.walk(ReadInput::Resume, START_US / 1_000, &mut sink);
                let holds = link.left.get() != 0;
                assert_eq!(walked, if holds { Walked::Held } else { Walked::Done });
                assert_eq!(link.asked.get(), 0, "told as a unit was let go of");
                (read.taken(), link.left.get(), sink.asks.get())
            })
        }

        /// `run` over the established session of a pump of `link`.
        fn over<T>(
            link: &Rc<Whole>,
            run: impl FnOnce(&mut SessionPump<Moved, Rc<Whole>>) -> T,
        ) -> T {
            let now_us = Arc::new(AtomicU64::new(START_US));
            let runtime = CoopRuntime::try_new(Moved(now_us)).expect("the heap has room");
            let clock = CoopTime::new(&runtime);
            let (actions, _hold, _key) = held(super::Null, clock);
            let config = SessionDriveConfig {
                timeouts: SessionTimeouts::from_build(),
                role: SessionRole::Initiator,
                max_iters: None,
            };
            let mut pump = SessionPump::try_new(
                runtime,
                Rc::clone(link),
                actions,
                SessionEntropy::try_new(Counting(0)).expect("the heap has room"),
                config,
            )
            .expect("the heap has room");
            pump.record.session.engine.process_event(E::InitAckReceived);
            pump.record.session.engine.process_event(E::OpenAckReceived);
            assert!(pump.is_established(), "CONTROL: a take of several units");
            run(&mut pump)
        }

        /// The unit that carries the peer's Close is the last of its run, the Close behind another
        /// message of the unit too: the units behind it stay the link's. Turned red by a take that
        /// ends as another unit's does where its session left its establishment
        /// (`LinkSession::take_input_now`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_take_that_read_the_peers_close_is_the_last_of_its_run() {
            use wz_session_core::handshake_encode::encode_close;
            let close = encode_close(0, true).to_vec();
            let mut behind = encode_keep_alive().to_vec();
            behind.extend_from_slice(&close);
            for unit in [close, behind] {
                let link = Whole::of_unit(3, unit);
                over(&link, |SessionPump { record, peer, .. }| {
                    let mut sink = Asked {
                        on: true,
                        asks: Cell::new(0),
                    };
                    let mut read = FaceRead::over(PumpRx {
                        session: &mut record.session,
                        transport: &mut record.transport,
                        peer,
                        rest: TakeRest::default(),
                    });
                    read.walk(ReadInput::Resume, START_US / 1_000, &mut sink);
                    assert_eq!((read.taken(), link.left.get()), (1, 2));
                    assert!(
                        !record.session.is_established(),
                        "CONTROL: the unit closed it"
                    );
                });
            }
        }

        /// What a walk is told of the link past a take that brought nothing is what the link said as
        /// it let go of the unit before: the link is asked nothing more, and input behind the take
        /// is the next walk's. The answer stands for one end: a walk that takes nothing asks. Turned
        /// red by an end that asks its link past a take (`LinkSession::over`), and by one that says
        /// the same answer twice.
        #[test]
        fn a_walk_asks_its_link_nothing_after_a_take() {
            let link = Whole::of(1);
            over(&link, |SessionPump { record, peer, .. }| {
                let mut rx = PumpRx {
                    session: &mut record.session,
                    transport: &mut record.transport,
                    peer,
                    rest: TakeRest::default(),
                };
                let mut sink = Asked {
                    on: true,
                    asks: Cell::new(0),
                };
                assert_eq!(rx.take(START_US / 1_000, false, &mut sink), TakeEnd::Unit);
                assert_eq!(link.left.get(), 1, "the unit is the walk's still");
                assert_eq!(rx.take(START_US / 1_000, true, &mut sink), TakeEnd::Nothing);
                link.left.set(1);
                assert!(!rx.over(), "none was held as the unit was let go of");
                assert_eq!(link.asked.get(), 0);
                assert!(rx.over(), "asked, as no take told");
                assert_eq!(link.asked.get(), 1);
            });
        }

        /// The end of a unit whose record was handed asks the link for the unit behind it, which the
        /// walk that goes on reads with nothing asked again, and is the walk's end where the link
        /// gives none. Turned red by an end that lets go of the unit alone
        /// (`LinkSession::ends_with`), and by a take that passes over a unit it did not read
        /// (`LinkSession::take_input_now`).
        #[test]
        fn a_handed_record_that_ends_its_unit_leaves_the_walk_the_next_one() {
            let link = Whole::of(2);
            over(&link, |SessionPump { record, peer, .. }| {
                let mut sink = Asked {
                    on: true,
                    asks: Cell::new(0),
                };
                let mut rest = TakeRest::default();
                let now = START_US / 1_000;
                let took = record.take_input_now(peer, now, false, &mut rest, &mut sink);
                assert_eq!(took, TakeEnd::Unit);
                let (Some(first), false) = rest.unit() else {
                    panic!("CONTROL: the first unit is the walk's still");
                };
                let Err(mut rest) = record.ends_with(first, WalkedBy::READER) else {
                    panic!("the link holds a unit behind the first");
                };
                assert!(matches!(rest.unit(), (Some(_), true)), "given, not read");
                assert_eq!(link.left.get(), 1, "the first alone was let go of");
                let took = record.take_input_now(peer, now, true, &mut rest, &mut sink);
                assert_eq!(took, TakeEnd::Unit);
                assert_eq!(link.left.get(), 1, "the unit given was read");
                let (Some(second), false) = rest.unit() else {
                    panic!("the second unit is read, and the walk's still");
                };
                let ends = record.ends_with(second, WalkedBy::READER);
                assert!(matches!(ends, Ok(false)));
                assert_eq!(link.left.get(), 0);
                assert_eq!(link.asked.get(), 0, "told as a unit was let go of");
            });
        }

        /// A link that gives no unit behind a handed record's own and says its session reads on, as one
        /// that ended there says, ends the walk with a next one that waits for nothing. Turned red by
        /// an end that says the link holds none (`LinkSession::ends_with`), whose session would hear
        /// of its link's end at the next input alone.
        #[test]
        fn a_link_with_no_unit_behind_a_handed_record_has_its_session_read_on() {
            let link = Whole::of(2);
            over(&link, |SessionPump { record, peer, .. }| {
                let mut sink = Asked {
                    on: true,
                    asks: Cell::new(0),
                };
                let mut rest = TakeRest::default();
                let took =
                    record.take_input_now(peer, START_US / 1_000, false, &mut rest, &mut sink);
                assert_eq!(took, TakeEnd::Unit);
                let (Some(unit), false) = rest.unit() else {
                    panic!("CONTROL: the unit is the walk's still");
                };
                link.shut.set(true);
                let ends = record.ends_with(unit, WalkedBy::READER);
                assert!(matches!(ends, Ok(true)));
            });
        }

        /// Each unit behind the first of a walk is read at an instant of its own, which the sink is
        /// told before the unit's records: behind the one after which the walk served the session's
        /// time (`ReadInput::Due`) as behind any other. Turned red by a take that reads the walk's
        /// next unit as its first, which reads no clock and tells nothing
        /// (`LinkSession::take_input_now`).
        #[test]
        fn a_unit_behind_the_service_of_a_walk_is_read_at_an_instant_of_its_own() {
            /// A sink that notes the instants it is told a walk goes on at.
            #[derive(Default)]
            struct Told(Vec<Option<u64>>);

            impl EventSink for Told {
                fn event(&mut self, _event: IterationEvent<'_, '_>) {}

                fn reads_on(&self) -> bool {
                    true
                }

                fn takes_units(&mut self, _begun: bool) {}

                fn goes_on(&mut self, now_ms: Option<u64>) {
                    self.0.push(now_ms);
                }
            }

            for input in [ReadInput::Resume, ReadInput::Due] {
                let link = Whole::of(3);
                over(&link, |SessionPump { record, peer, .. }| {
                    let now_ms = record.session.now_ms();
                    let mut read = FaceRead::over(PumpRx {
                        session: &mut record.session,
                        transport: &mut record.transport,
                        peer,
                        rest: TakeRest::default(),
                    });
                    let mut sink = Told::default();
                    read.walk(input, now_ms, &mut sink);
                    assert_eq!(read.taken(), 3, "CONTROL: one walk took them");
                    assert_eq!(sink.0, [Some(now_ms); 2], "before the second and the third");
                });
            }
        }

        /// A walk that serves the session's time and takes nothing tells what the link holds, which
        /// the reader's next wait is passed over for. Turned red by a receive that answers for a
        /// take where none was made (`LinkSession::over`).
        #[test]
        fn a_walk_that_takes_nothing_tells_what_the_link_holds() {
            for (units, walked) in [(0, Walked::Done), (1, Walked::Held)] {
                let link = Whole::of(units);
                over(&link, |SessionPump { record, peer, .. }| {
                    let rx = PumpRx {
                        session: &mut record.session,
                        transport: &mut record.transport,
                        peer,
                        rest: TakeRest::default(),
                    };
                    let mut sink = Asked {
                        on: true,
                        asks: Cell::new(0),
                    };
                    let told = FaceRead::over(rx).serve(START_US / 1_000, &mut sink);
                    assert_eq!(told, walked, "{units}");
                });
                assert_eq!(link.left.get(), units, "none was taken");
            }
        }

        /// A take that finds a part of an answer tells a sink that hears parts of it, and no other sink;
        /// one that no part came to tells nothing. Of a part its link cannot lend, that it came is told.
        /// Turned red by a part told to a sink that hears none, by what the link held before told again,
        /// or by a part that is not lent passed over.
        #[cfg(feature = "hears-parts")]
        #[test]
        fn a_part_of_an_answer_is_told_to_a_sink_that_hears_parts() {
            use wz_session_core::network_message::Answered;
            use wz_session_core::wire_const::{FLAG_T_FRAME_R, N_MID_RESPONSE, T_MID_FRAME};

            struct Hearing {
                hears: bool,
                told: Vec<Option<Answered>>,
            }

            impl EventSink for Hearing {
                fn event(&mut self, event: IterationEvent<'_, '_>) {
                    match event {
                        IterationEvent::AnswerComes(answered) => self.told.push(Some(answered)),
                        IterationEvent::PartComes => self.told.push(None),
                        _ => {}
                    }
                }

                fn hears_parts(&mut self) -> bool {
                    self.hears
                }

                fn takes_units(&mut self, _begun: bool) {}
            }

            // The answer's head alone: its key and its value are still to come.
            let part = alloc::vec![T_MID_FRAME | FLAG_T_FRAME_R, 0, N_MID_RESPONSE | 0x20, 9];
            let answered = alloc::vec![Some(Answered::Request(9))];
            for (hears, came, lent, told) in [
                (true, true, true, answered),
                (true, true, false, alloc::vec![None]),
                (false, true, true, Vec::new()),
                (true, false, true, Vec::new()),
            ] {
                let link = Whole::of_unit(0, part.clone());
                link.part.set(came);
                link.shut.set(!lent);
                over(&link, |SessionPump { record, peer, .. }| {
                    let mut sink = Hearing {
                        hears,
                        told: Vec::new(),
                    };
                    let mut read = FaceRead::over(PumpRx {
                        session: &mut record.session,
                        transport: &mut record.transport,
                        peer,
                        rest: TakeRest::default(),
                    });
                    for _ in 0..2 {
                        read.walk(ReadInput::Resume, START_US / 1_000, &mut sink);
                    }
                    assert_eq!(sink.told, told, "hears {hears}, came {came}, lent {lent}");
                });
            }
        }

        /// Whether the session of `link` stands once its lease ended and its time was served with
        /// none of its input taken, `hears` what the link holds unread or not.
        fn stands_past_its_lease(link: &Rc<Whole>, hears: bool) -> bool {
            over(link, |SessionPump { record, peer, .. }| {
                let past_ms = START_US / 1_000 + record.session.actions().adopted_lease_ms() + 1;
                if hears {
                    record.hear_unread(past_ms);
                }
                let rx = PumpRx {
                    session: &mut record.session,
                    transport: &mut record.transport,
                    peer,
                    rest: TakeRest::default(),
                };
                let mut sink = Asked {
                    on: true,
                    asks: Cell::new(0),
                };
                FaceRead::over(rx).serve(past_ms, &mut sink);
                record.is_established()
            })
        }

        /// A link whose input waits unread as its lease ends stands, the unit its link's still; a
        /// silent one ends, one whose port has a new source to take as well, and one that a part of
        /// a unit came to stands. CONTROL: the same unread unit with nothing heard ends with its
        /// lease. Turned red by a `LinkSession::hear_unread` that passes over the unit or the part,
        /// or that hears a link holding nothing or another's source.
        #[test]
        fn a_lease_ends_no_link_whose_input_waits_unread() {
            let holding = Whole::of(1);
            assert!(stands_past_its_lease(&holding, true));
            assert_eq!(holding.left.get(), 1, "the unit is read later");
            let parted = Whole::of(0);
            parted.part.set(true);
            assert!(stands_past_its_lease(&parted, true), "a part came");
            #[cfg(feature = "session-unicast-accept")]
            {
                let sourced = Whole::of(0);
                sourced.sourced.set(true);
                assert!(!stands_past_its_lease(&sourced, true), "another's source");
            }
            assert!(!stands_past_its_lease(&Whole::of(0), true), "silent");
            assert!(!stands_past_its_lease(&Whole::of(1), false), "CONTROL");
        }

        /// A link whose pool has no buffer to read with as its lease ends is not judged: it stands
        /// for as long as the pool is dry, looked at again after a while each time, and the look
        /// that finds a buffer ends it where nothing of its peer's waits and keeps it where a unit
        /// does. A lease with time left is not put off. Turned red by a dry pool counted as the
        /// peer heard, whose link stands for another lease, by one counted as its silence, and by
        /// a lease put off to no later instant.
        #[cfg(feature = "session-unicast-accept")]
        #[test]
        fn a_lease_is_judged_once_a_dry_pool_has_a_buffer() {
            for (units, stands) in [(0, false), (1, true)] {
                let link = Whole::of(0);
                over(&link, |SessionPump { record, peer, .. }| {
                    let lease_ms = record.session.actions().adopted_lease_ms();
                    let due =
                        |session: &wz_session_core::session_actions::SessionLinkActions<_, _>| {
                            wz_session_core::drive::lease_wake_deadline(session)
                                .expect("an established session has a lease")
                        };
                    let mut at_ms = due(record.session.actions());
                    wz_session_core::drive::put_off_lease(
                        record.session.actions(),
                        at_ms - 1,
                        || unreachable!("a lease with time left asks nothing"),
                    );
                    assert_eq!(
                        due(record.session.actions()),
                        at_ms,
                        "a lease with time left"
                    );
                    let mut judge = |at_ms: u64| {
                        record.hear_unread(at_ms);
                        let rx = PumpRx {
                            session: &mut record.session,
                            transport: &mut record.transport,
                            peer: &*peer,
                            rest: TakeRest::default(),
                        };
                        let mut sink = Asked {
                            on: true,
                            asks: Cell::new(0),
                        };
                        FaceRead::over(rx).serve(at_ms, &mut sink);
                        record
                            .is_established()
                            .then(|| due(record.session.actions()))
                    };
                    link.starved.set(true);
                    for _ in 0..3 {
                        let next_ms = judge(at_ms).expect("no buffer tells of no silence");
                        assert!(at_ms < next_ms && next_ms < at_ms + lease_ms / 2);
                        at_ms = next_ms;
                    }
                    link.starved.set(false);
                    link.left.set(units);
                    assert_eq!(judge(at_ms).is_some(), stands, "{units} unit(s)");
                });
            }
        }

        /// A link that holds input and hands no unit of it says so, so its session reads it at a
        /// later take. Turned red by a `SessionDatagramLink::unit_after` that takes no unit for no
        /// input.
        #[test]
        fn a_link_that_hands_no_unit_says_what_it_holds() {
            let link = Whole::of(2);
            let unit = link.next_unit().expect("two are held");
            link.shut.set(true);
            let after = |unit| link.unit_after(unit, WalkedBy::READER);
            assert_eq!(after(unit).err(), Some(true));
            assert_eq!(link.left.get(), 1, "CONTROL: the unit was passed over");
            link.shut.set(false);
            let unit = link.next_unit().expect("one is held");
            assert_eq!(after(unit).err(), Some(false));
        }

        /// A walk asks its sink whether it reads on at the units behind its first alone: one that
        /// finds one unit asks nothing, one the sink does not read on to stays in the link
        /// uncounted, and the bound of its run ends it with no question. Turned red by a take that
        /// asks after each unit, that counts or hands over the unit its sink refused, or that lets
        /// it go (`LinkSession::take_input_now`).
        #[test]
        fn a_walk_asks_its_sink_at_the_units_behind_its_first_alone() {
            assert_eq!(taken(1, true), (1, 0, 0), "one unit asks nothing");
            assert_eq!(taken(3, true), (3, 0, 2), "every unit held");
            assert_eq!(taken(3, false), (1, 2, 1), "the refused one stays");
            assert_eq!(taken(33, true), (32, 1, 31), "the bound of a run");
        }

        /// A sink that reads no unit behind its first and takes the ends its link holds past it is
        /// handed one unit more where that begins with an end, and none where it does not; what lies
        /// behind stays in the link, whatever it is. The CONTROL is a sink that takes none. Turned red by
        /// a take that leaves the unit unlooked at, that reads on past the ends' unit, or that reads one
        /// that begins with anything else (`LinkSession::take_input_now`).
        #[test]
        fn a_walk_over_with_its_read_takes_one_unit_of_ends_behind_it() {
            use wz_session_core::wire_const::{N_MID_RESPONSE_FINAL, T_MID_FRAME};

            struct Ends {
                takes: bool,
                alone: bool,
            }
            impl EventSink for Ends {
                fn event(&mut self, _event: IterationEvent<'_, '_>) {}

                fn reads_on(&self) -> bool {
                    false
                }

                fn takes_ends(&mut self) -> bool {
                    self.alone = self.takes;
                    self.takes
                }

                fn ends_alone(&self) -> bool {
                    self.alone
                }

                fn takes_units(&mut self, _begun: bool) {}
            }

            let end = alloc::vec![T_MID_FRAME, 1, N_MID_RESPONSE_FINAL, 5];
            let keep_alive = encode_keep_alive().to_vec();
            for (unit, takes, taken) in [(&end, true, 2), (&end, false, 1), (&keep_alive, true, 1)]
            {
                let link = Whole::of_unit(4, unit.clone());
                over(&link, |SessionPump { record, peer, .. }| {
                    let mut read = FaceRead::over(PumpRx {
                        session: &mut record.session,
                        transport: &mut record.transport,
                        peer,
                        rest: TakeRest::default(),
                    });
                    let mut sink = Ends {
                        takes,
                        alone: false,
                    };
                    let walked = read.walk(ReadInput::Resume, START_US / 1_000, &mut sink);
                    assert_eq!(walked, Walked::Held);
                    assert_eq!(read.taken(), taken, "{unit:?}, takes {takes}");
                    assert_eq!(link.left.get(), 4 - taken, "the rest stays");
                });
            }
        }

        /// Turned red by a step that hands the session's timers the time only when it found no
        /// input: the flooded session then never sends a KeepAlive, and the peer's lease of it
        /// runs out while it is reading.
        #[test]
        fn a_flooded_session_sends_its_keepalives_when_an_idle_one_does() {
            let idle = keepalives_sent(false);
            assert!(
                !idle.is_empty(),
                "CONTROL: an idle session sends a KeepAlive within the span"
            );
            assert_eq!(keepalives_sent(true), idle);
        }
    }
}

#[cfg(all(test, feature = "reassembly", not(feature = "session-slot")))]
mod in_place_tests {
    use super::{Becomes, Stage};
    use alloc::boxed::Box;
    use core::cell::Cell;

    /// Counts its drops in the cell it was made with.
    struct Counted<'a>(&'a Cell<u32>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// The parts are handed to the maker, which writes the value where they lay; the value is
    /// lent on each time after and dropped once, with the place, and the parts are not dropped
    /// again.
    #[test]
    fn the_value_is_built_of_the_parts_in_their_place_and_each_is_dropped_once() {
        let (parts_drops, value_drops) = (Cell::new(0), Cell::new(0));
        {
            let mut place = Becomes::new(Counted(&parts_drops));
            let value = place
                .build(|parts, slot| {
                    drop(parts);
                    Some(slot.write(Counted(&value_drops)))
                })
                .expect("written in its place");
            assert_eq!(value.0.get(), 0, "built and lent, not dropped");
            assert_eq!(parts_drops.get(), 1, "the parts were taken and let go of");
            assert!(
                place.build(|_parts, _slot| None).is_some(),
                "built once, lent again"
            );
        }
        assert_eq!(value_drops.get(), 1, "dropped once, with the place");
        assert_eq!(parts_drops.get(), 1);
    }

    /// Parts written in a place marked as holding them are handed to the maker as parts handed in
    /// whole are, and the value built of them is dropped once, with the place. Turned red by a
    /// place whose mark is left as it was, which builds nothing.
    #[test]
    fn parts_written_in_their_place_are_built_as_parts_handed_in_are() {
        let (parts_drops, value_drops) = (Cell::new(0), Cell::new(0));
        let mut place = core::mem::MaybeUninit::new(Becomes::<Counted<'_>, Counted<'_>> {
            place: core::mem::MaybeUninit::uninit(),
            stage: Stage::Empty,
        });
        // SAFETY: the place is this test's and aligned for its type, and the parts are written
        // whole before it is read.
        let becomes = unsafe {
            Becomes::hold_parts_at(place.as_mut_ptr()).write(Counted(&parts_drops));
            place.assume_init_mut()
        };
        let value = becomes
            .build(|parts, slot| {
                drop(parts);
                Some(slot.write(Counted(&value_drops)))
            })
            .expect("built of the parts written in their place");
        assert_eq!(value.0.get(), 0, "built and lent, not dropped");
        assert_eq!(parts_drops.get(), 1, "the parts were handed to the maker");
        // SAFETY: the place is whole, and dropped here once.
        unsafe { place.assume_init_drop() };
        assert_eq!((parts_drops.get(), value_drops.get()), (1, 1));
    }

    /// Parts never built into a value are dropped once, with the place.
    #[test]
    fn parts_never_built_are_dropped_with_the_place() {
        let drops = Cell::new(0);
        {
            let _place = Becomes::<Counted<'_>, u32>::new(Counted(&drops));
        }
        assert_eq!(drops.get(), 1);
    }

    /// A maker that lends back a value it did not write in the place is refused, and the place,
    /// its parts taken and nothing built, lends nothing and drops nothing from then on.
    #[test]
    fn a_maker_that_lends_back_another_value_is_refused() {
        let elsewhere: &'static mut u32 = Box::leak(Box::new(7));
        let mut place = Becomes::<(), u32>::new(());
        assert!(place.build(|(), _slot| Some(elsewhere)).is_none());
        assert!(
            place.build(|(), _slot| None).is_none(),
            "nothing was built, and the parts are gone"
        );
    }
}

/// The step of a pump in the slot profile, whose role is activated by its first step.
#[cfg(all(test, feature = "session-slot"))]
mod slot_step_tests {
    use core::cell::Cell;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::link::{BoxedLinkDriver, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::session_init_params::{cookie_bytes, SessionInitParams};
    use wz_session_core::session_slot::SessionSlots;
    use wz_session_core::session_timeouts::SessionTimeouts;
    use wz_session_core::signing_key::SigningKey;

    use super::{PumpSlots, SessionDatagramLink, SessionDriveConfig, SessionRole};
    use crate::session_runtime::new_session_in_slot;
    use crate::{ClockSource, CoopRuntime, CoopTime, RuntimeCell};

    #[derive(Clone, Copy)]
    struct Stopped;
    impl ClockSource for Stopped {
        fn now_us(&self) -> u64 {
            1_000_000
        }
    }

    /// The times the session opened its link through its driver.
    static OPENED: AtomicUsize = AtomicUsize::new(0);

    /// A driver that counts the opens the session asks of it.
    struct Counted;
    impl BoxedLinkDriver for Counted {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {
            OPENED.fetch_add(1, Ordering::SeqCst);
        }
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// A link that notes how often the session had opened it when the session first asked it for
    /// a unit.
    #[derive(Default)]
    struct Noting {
        asked_after: Cell<Option<usize>>,
    }
    impl SessionDatagramLink for Noting {
        fn service(&self) {}
        fn next_unit(&self) -> Option<super::HeldUnit> {
            if self.asked_after.get().is_none() {
                self.asked_after.set(Some(OPENED.load(Ordering::SeqCst)));
            }
            None
        }
        fn unit_over(&self, _unit: super::HeldUnit, _after: super::AfterUnit) -> bool {
            false
        }
    }

    struct Counting(u8);
    impl wz_session_core::entropy::EntropySource for Counting {
        fn try_fill_bytes(
            &mut self,
            buf: &mut [u8],
        ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
            for slot in buf.iter_mut() {
                *slot = self.0;
                self.0 = self.0.wrapping_add(1);
            }
            Ok(())
        }
    }

    fn params() -> SessionInitParams {
        SessionInitParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: wz_session_core::session_zid::SessionZid::from_array([0x0A; 4]),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: cookie_bytes([]),
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
            cookie_signing_key: SigningKey::from_slice(&[7u8; 32]).expect("key").into(),
            region: None,
        }
    }

    static RUNTIME: RuntimeCell<Stopped, 1, 64, 1> = RuntimeCell::new();
    static SESSIONS: SessionSlots<
        CoopRuntime<Stopped, Counted>,
        CoopTime<Stopped>,
        Counted,
        Counting,
        1,
    > = SessionSlots::new();
    static PUMPS: PumpSlots<Stopped, Noting, 1, Counted> = PumpSlots::new();

    /// The first step of a dialling pump activates its role, whose machine opens its link
    /// (`LinkOpening`'s `link_driver_open`), before the link is asked for a unit: what the link
    /// held before the role was active is read by a session that has its role. Turned red by a
    /// step that walks the link's input before its opening (`LinkSession::open_step`), which asks
    /// the link while the machine has not opened it.
    #[test]
    fn the_first_step_asks_the_link_for_a_unit_only_once_the_role_is_active() {
        let runtime: CoopRuntime<Stopped, Counted> =
            RUNTIME.start(Stopped).expect("the runtime is started once");
        let Ok(claim) = SESSIONS.claim(Counted, Counting(1)) else {
            panic!("a session slot is free");
        };
        let (actions, entropy) = new_session_in_slot(claim, params, CoopTime::new(&runtime));
        let config = SessionDriveConfig {
            timeouts: SessionTimeouts::from_build(),
            role: SessionRole::Initiator,
            max_iters: None,
        };
        let Ok(mut pump) =
            PUMPS.claim(runtime.clone(), Noting::default(), actions, entropy, config)
        else {
            panic!("a pump cell is free");
        };
        assert_eq!(
            OPENED.load(Ordering::SeqCst),
            0,
            "a pump of the slot profile opens nothing when it is built"
        );
        assert!(pump
            .step(&mut |_event: IterationEvent<'_, '_>| {})
            .is_none());
        let asked_after = pump.link().asked_after.get();
        assert!(
            asked_after.is_some_and(|opened| opened >= 1),
            "the link was first asked after {asked_after:?} opens, not after the role's"
        );
    }
}

#[cfg(all(test, feature = "serial"))]
mod serial_line_tests {
    use super::{SerialLine, SerialPath};
    use core::mem::size_of;
    use wz_session_core::locator_grammar::SerialAddress;

    /// A device line reads back its path and a pin line its pins, the one path slot empty for
    /// pins; the line is its path's slot and a pin pair, no larger. Red when a pin line reads as
    /// a device, a device as pins, or the line holds its kinds apart again.
    #[test]
    fn a_serial_line_holds_one_path_slot_and_reads_back_its_kind() {
        let path = SerialPath::new("/dev/ttyACM0").expect("a short path");
        let device = SerialLine::device(path);
        assert_eq!(device.address(), SerialAddress::Device("/dev/ttyACM0"));
        let pins = SerialLine::pins(3, 4);
        assert_eq!(pins.address(), SerialAddress::Pins { tx: 3, rx: 4 });
        assert_ne!(device, pins);
        assert!(SerialPath::EMPTY.is_empty() && !path.is_empty());
        assert_eq!(
            size_of::<SerialLine>(),
            (size_of::<SerialPath>() + 2 * size_of::<u32>())
                .div_ceil(core::mem::align_of::<SerialLine>())
                * core::mem::align_of::<SerialLine>()
        );
    }
}

/// What each stack that listens on links of its own beside a stack that carries `tls/` is held to:
/// the stack beside is handed an endpoint's text and its row, by which its material is found.
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
pub(crate) mod listen_row_tests {
    use core::net::{Ipv4Addr, SocketAddr};

    use super::{LinkOpenError, Locator, SessionLinks};
    use crate::stream_link::{NoDial, StreamDial};

    const AT: SocketAddr = SocketAddr::new(core::net::IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9)), 0);
    const ENDPOINT: &str = "tls/192.0.2.9:0#k=v";
    const ROW: usize = 4;

    /// The answer of a stand-in asked for a port: one way for the endpoint and the row a test
    /// hands ([`the_stack_beside_is_handed_the_row`]), another for any other.
    pub(crate) fn answer(endpoint: &str, row: Option<usize>) -> LinkOpenError {
        if endpoint == ENDPOINT && row == Some(ROW) {
            LinkOpenError::AddressInUse
        } else {
            LinkOpenError::Unsupported
        }
    }

    /// A `tls/` dial that opens nothing and says what its listen was handed ([`answer`]).
    #[derive(Clone, Copy)]
    pub(crate) struct Secure;

    impl StreamDial for Secure {
        type Stream = <NoDial as StreamDial>::Stream;
        type Listener = <NoDial as StreamDial>::Listener;

        fn dial(&self, _to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn listen_for(
            &self,
            _at: SocketAddr,
            endpoint: &str,
            row: Option<usize>,
        ) -> Result<Self::Listener, LinkOpenError> {
            Err(answer(endpoint, row))
        }
    }

    /// What a stand-in names the interface a group's endpoint leaves open, in the builds of the links
    /// whose tests wrap one.
    #[cfg(any(
        feature = "serial",
        feature = "ws",
        feature = "unixpipe",
        feature = "quic",
        all(feature = "dtls", feature = "udp-listen"),
        all(
            feature = "app-link",
            any(feature = "unixsock-stream", feature = "vsock")
        )
    ))]
    pub(crate) fn names_beside(group: &mut wz_session_core::group_locator::UdpGroup) -> bool {
        group.name_iface("beside0")
    }

    /// The interface a group's endpoint leaves open is named by the stack beside `links`, whose
    /// stand-in names it with [`names_beside`].
    #[cfg(any(
        feature = "serial",
        feature = "ws",
        feature = "unixpipe",
        feature = "quic",
        all(feature = "dtls", feature = "udp-listen"),
        all(
            feature = "app-link",
            any(feature = "unixsock-stream", feature = "vsock")
        )
    ))]
    pub(crate) fn the_stack_beside_names_the_interface(links: &impl SessionLinks) {
        let mut group = wz_session_core::group_locator::parse_group_locator(
            "udp/239.1.2.3:7447#iface=auto",
            wz_session_core::group_locator::PairRule::OF_THE_BUILD,
        )
        .expect("a group");
        let group = group.udp_mut().expect("a UDP group");
        assert!(links.choose_group_interface(
            group,
            #[cfg(feature = "link-settings")]
            wz_session_core::link_settings::LinkCarrier::Config,
        ));
        assert_eq!(group.iface(), Some("beside0"));
    }

    /// The stack beside `links` is handed the endpoint's text and its row, and neither for a port
    /// no text names (the CONTROL).
    pub(crate) fn the_stack_beside_is_handed_the_row(links: &impl SessionLinks) {
        let at = Locator::tls(AT);
        assert_eq!(
            links.open_listener_for(at, ENDPOINT, Some(ROW)).err(),
            Some(LinkOpenError::AddressInUse)
        );
        assert_eq!(
            links.open_listener(at).err(),
            Some(LinkOpenError::Unsupported),
            "CONTROL"
        );
    }
}

/// A wait's bound reaches a platform that counts milliseconds whole: a part of one is waited for
/// as one, so a due under a millisecond is no look of no time made again and again. Turned red by
/// a conversion that rounds down (`999` would ask `0`, `1_500` would ask `1`).
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod wait_ms_tests {
    use super::{wait_ms, LOOK_US};

    #[test]
    fn a_part_of_a_millisecond_is_waited_for_whole() {
        assert_eq!(wait_ms(0), 0, "CONTROL: no bound is a look of no time");
        assert_eq!(wait_ms(1), 1);
        assert_eq!(wait_ms(999), 1);
        assert_eq!(wait_ms(1_000), 1);
        assert_eq!(wait_ms(1_500), 2);
        assert_eq!(wait_ms(LOOK_US), 1, "a look is a millisecond");
        let most_us = u64::from(u32::MAX) * 1_000;
        assert_eq!(wait_ms(most_us - 1), u32::MAX, "the last a u32 holds");
        assert_eq!(wait_ms(most_us + 1), u32::MAX, "one past it");
        assert_eq!(wait_ms(u64::MAX), u32::MAX, "past a u32, its most");
    }
}

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod bell_sleepers_tests {
    use super::BellSleepers;

    /// A ring is for those asleep as it was made: each that wakes has it rung again until none of them
    /// is left, and one that went to sleep after it is none of them. The CONTROL is a ring with none
    /// asleep. Turned red by one that wakes and passes nothing on, or by one that slept after the ring
    /// counted among those it was for.
    #[test]
    fn a_ring_is_passed_on_until_all_it_was_for_woke() {
        let mut sleepers = BellSleepers::none();
        assert!(!sleepers.ring(), "CONTROL: none asleep");
        let first = sleepers.sleeps();
        let second = sleepers.sleeps();
        assert!(!sleepers.owes_a_ring());
        assert!(sleepers.ring());
        let late = sleepers.sleeps();
        assert_eq!([first, second, late], [1, 1, 2]);
        assert!(sleepers.wakes(late), "it took what was for the other two");
        assert!(sleepers.wakes(first), "one is left");
        assert!(!sleepers.wakes(second), "none is");
        assert_eq!(sleepers.rings(), 2);
    }
}

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod any_set_tests {
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::{AnySet, ReadySet, WaitOn};

    /// What the set below was asked, one decimal digit a call, and how many of it were dropped.
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    static DROPS: AtomicUsize = AtomicUsize::new(0);

    fn asked(digit: usize) {
        let _ = ASKED.try_update(Ordering::SeqCst, Ordering::SeqCst, |was| {
            Some(was.wrapping_mul(10).wrapping_add(digit))
        });
    }

    /// A set that answers from what it was asked with, of bytes of its own.
    struct Echo(usize);

    impl ReadySet for Echo {
        fn hold(&self, _on: WaitOn, key: usize, room: bool) -> bool {
            asked(1);
            key == self.0 && room
        }

        fn let_go(&self, _on: WaitOn) {
            asked(2);
        }

        fn wake(&self) {
            asked(3);
        }

        fn wait(&self, keys: &mut [usize], timeout_ms: u32) -> usize {
            asked(4);
            keys[0] = self.0;
            timeout_ms as usize
        }

        fn wait_awake(&self, keys: &mut [usize], budget_ns: u64) -> Option<usize> {
            asked(5);
            keys[1] = self.0;
            usize::try_from(budget_ns).ok().filter(|&found| found > 0)
        }

        fn handle(&self) -> Option<usize> {
            asked(6);
            Some(self.0)
        }
    }

    impl Drop for Echo {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Each call of an owned set reaches the set's call of that name with what it was asked, and
    /// brings back its answer, "none" and zero told apart; the set is dropped once, with its owner.
    /// Turned red by an ask answered by another call, a refusal read as a link held, or a set left
    /// or dropped twice.
    #[test]
    fn an_owned_set_answers_as_the_set_it_was_made_of() {
        let set = AnySet::try_new(Echo(7)).expect("the heap has room");
        let on = WaitOn::AppLink(3);
        let mut keys = [0usize; 2];
        assert!(set.hold(on, 7, true));
        assert!(!set.hold(on, 7, false), "the set's refusal");
        assert!(!set.hold(on, 8, true), "the key handed on");
        set.let_go(on);
        set.wake();
        assert_eq!(set.wait(&mut keys, 0), 0);
        assert_eq!(set.wait(&mut keys, 2), 2);
        assert_eq!(set.wait_awake(&mut keys, 0), None, "a budget passed");
        assert_eq!(set.wait_awake(&mut keys, 1), Some(1));
        assert_eq!(keys, [7, 7], "written by the set");
        assert_eq!(set.handle(), Some(7));
        assert_eq!(ASKED.load(Ordering::SeqCst), 1_112_344_556);
        assert_eq!(DROPS.load(Ordering::SeqCst), 0, "CONTROL: held");
        drop(set);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
mod take_rest_tests {
    use super::*;

    /// A walk that goes on holds the unit it ended at a record of as one with a record in it, or the
    /// one behind as not read, and stays its reader's. CONTROL: a walk that goes on from no unit holds
    /// no record. Turned red by a go-on that leaves the reader out, or that takes an unread unit for
    /// one with a record (`TakeRest::go_on`).
    #[test]
    fn a_walk_that_goes_on_keeps_its_reader() {
        let bytes = [0u8; 4];
        // SAFETY: the bytes outlive the unit, and no link writes them.
        let unit = unsafe { HeldUnit::at(&bytes, bytes.len()) };
        for (held, unread, record) in [
            (Some(unit), false, true),
            (Some(unit), true, false),
            (None, false, false),
        ] {
            let mut rest = TakeRest::walked_by(WalkedBy::WAITER);
            rest.go_on(held, unread);
            assert_eq!((rest.record, rest.unread), (record, unread));
            assert_eq!(rest.unit.map(HeldUnit::used), held.map(HeldUnit::used));
            assert_eq!(rest.by, WalkedBy::WAITER);
        }
    }
}

#[cfg(test)]
mod close_clock_tests {
    use super::CloseClock;

    /// Waits ended early take what the clock under the close's says they took. Turned red by a wait
    /// counted whole beside a clock that moves.
    #[test]
    fn a_clock_that_moves_times_the_waits_alone() {
        let mut clock = CloseClock::begun_at(7);
        assert_eq!(clock.at(7), 0, "from its beginning");
        for gone_us in (100..=1_000).step_by(100) {
            clock.waited(CloseClock::TICK_US);
            assert_eq!(clock.at(7 + gone_us), gone_us);
        }
        assert_eq!(clock.now_us(), 1_000, "the last reading");
    }

    /// Where that clock stands still the waits are counted, each at least a tick, and dropped as it
    /// moves on, a reading in between left as it was until the clock passed it. Turned red by a count
    /// kept beside the step that holds its waits, or by a reading that goes back.
    #[test]
    fn a_clock_of_steps_holds_the_waits_it_stood_for_once() {
        const STEP_US: u64 = 10_000;
        let mut clock = CloseClock::begun_at(0);
        for wait in 1..10 {
            clock.waited(0);
            assert_eq!(clock.at(0), wait * CloseClock::TICK_US);
        }
        clock.waited(5_000);
        assert_eq!(clock.at(0), 14_000, "a longer wait by its length");
        clock.waited(0);
        assert_eq!(clock.at(STEP_US), 14_000, "no less than before");
        clock.waited(0);
        assert_eq!(clock.at(STEP_US), 14_000, "a wait since, behind it yet");
        assert_eq!(clock.at(2 * STEP_US), 2 * STEP_US);
    }

    /// A clock set back leaves the reading where it was, and its waits go on being counted. Turned
    /// red by a reading that follows it back.
    #[test]
    fn a_clock_set_back_moves_no_reading() {
        let mut clock = CloseClock::begun_at(1_000);
        assert_eq!(clock.at(5_000), 4_000);
        assert_eq!(clock.at(0), 4_000);
        clock.waited(6_000);
        assert_eq!(clock.at(0), 6_000);
    }
}

#[cfg(test)]
mod locator_kind_tests {
    use super::{LinkProto, Locator, LocatorKind};
    use core::net::SocketAddr;

    /// Each IP locator is read as its protocol's kind, whatever end it reaches.
    #[test]
    fn an_ip_locator_is_the_kind_of_its_protocol() {
        let at = SocketAddr::from(([192, 0, 2, 1], 7447));
        assert_eq!(Locator::udp(at).kind(), LocatorKind::Ip(LinkProto::Udp));
        assert_eq!(Locator::tcp(at).kind(), LocatorKind::Ip(LinkProto::Tcp));
        assert_eq!(Locator::tls(at).kind(), LocatorKind::Ip(LinkProto::Tls));
    }

    /// A port is told as the end it is bound to with the pairs its endpoint states, its config left
    /// out, and as that end alone where the endpoint states none. A key the end's own text states
    /// stands as that text has it, once, and a serial line's config follows the pairs. Turned red by
    /// a pair lost, a key written twice, or metadata written after the config.
    #[cfg(feature = "endpoint-metadata")]
    #[test]
    fn a_port_is_told_with_what_its_endpoint_states() {
        use super::PortLocator;
        use core::fmt::Write;
        use wz_session_core::text_out::FixedText;
        // In place: a build without `alloc` runs this too.
        let told = |at: Locator, endpoint: &str, text: &str| {
            let mut written = FixedText::<64>::new();
            write!(written, "{}", PortLocator::of(at, endpoint)).expect("room for the text");
            assert_eq!(written.finish(), Ok(text), "{endpoint}");
        };
        let at = SocketAddr::from(([192, 0, 2, 1], 7447));
        let plain = Locator::tcp(at);
        told(plain, "tcp/192.0.2.1:0", "tcp/192.0.2.1:7447");
        told(
            plain,
            "tcp/192.0.2.1:0?prio=0-3;rel=1#iface=eth0",
            "tcp/192.0.2.1:7447?prio=0-3;rel=1",
        );
        #[cfg(feature = "quic")]
        told(
            Locator::quic_carrying(at, wz_session_core::locator::QuicCarriage::Datagrams),
            "quic/192.0.2.1:0?prio=2;rel=0",
            "quic/192.0.2.1:7447?rel=0;prio=2",
        );
        #[cfg(feature = "serial")]
        {
            // A build without the QoS of a link refuses a text that states a band.
            let endpoint = if cfg!(all(
                feature = "endpoint-metadata",
                feature = "session-extqos"
            )) {
                "serial/7.8?prio=1#baudrate=115200"
            } else {
                "serial/7.8#baudrate=115200"
            };
            let line = crate::locator_text::parse_locator(endpoint).expect("a pin pair");
            told(line, endpoint, endpoint);
        }
    }

    /// A DTLS locator is its own kind and no IP locator, written under its own scheme, and its
    /// widest text, the widest IPv6 end, is the bound it is written in, whole. Turned red by a
    /// bound one letter short (`LONGEST_DTLS_LOCATOR_LEN`) or by the locator read as `udp/`.
    #[cfg(feature = "dtls")]
    #[test]
    fn a_dtls_locator_is_its_own_kind_and_its_widest_text_is_written_whole() {
        use super::LONGEST_DTLS_LOCATOR_LEN;
        use core::net::{Ipv6Addr, SocketAddrV6};
        let at = SocketAddr::from(([192, 0, 2, 1], 7447));
        let dtls = Locator::dtls(at);
        assert_eq!(dtls.kind(), LocatorKind::Dtls);
        assert_eq!(dtls.as_ip(), None);
        assert_eq!(dtls.as_dtls().map(|d| d.at), Some(at));
        assert_eq!(dtls.text().finish(), Ok("dtls/192.0.2.1:7447"));
        let widest = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            65535,
            0,
            u32::MAX,
        ));
        let text = Locator::dtls(widest).text();
        assert_eq!(text.demanded(), LONGEST_DTLS_LOCATOR_LEN);
        assert!(text.finish().is_ok());
    }

    /// Each kind of handle comes back from its word as it went in, a word is never clear, and a
    /// value the word has no room for packs to none; the clear word and a kind no handle has
    /// unpack to none. Turned red by two kinds sharing their bits, a value cut to the word's room
    /// (`WAIT_VALUE` narrower), or a clear word read as a descriptor 0.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_wait_handle_packs_into_one_word_and_back() {
        use super::WaitOn;
        let top = u64::MAX >> 3;
        let wide = usize::try_from(top).map_or(WaitOn::Socket(usize::MAX), WaitOn::Socket);
        for on in [
            WaitOn::Socket(0),
            WaitOn::Socket(7),
            WaitOn::AppLink(0),
            WaitOn::AppLink(top),
            WaitOn::Wake(3),
            WaitOn::Event(0x7fff_0000),
            wide,
        ] {
            let word = on.packed().expect("room for the value");
            assert_ne!(word, 0, "{on:?}: a word is never clear");
            assert_eq!(WaitOn::unpacked(word), Some(on));
        }
        assert_eq!(WaitOn::AppLink(1 << 61).packed(), None);
        assert_eq!(
            WaitOn::unpacked(0),
            None,
            "CONTROL: the clear word is no handle"
        );
        assert_eq!(WaitOn::unpacked(7 << 61), None);
    }

    #[cfg(feature = "ws")]
    #[test]
    fn a_websocket_locator_is_its_own_kind() {
        let at = SocketAddr::from(([192, 0, 2, 1], 7447));
        assert_eq!(Locator::ws(at).kind(), LocatorKind::Ws);
    }

    /// A QUIC locator is its own kind and no IP locator, and its widest text, the widest IPv6
    /// end with both keys written at their widest, is the bound it is written in, whole; a locator
    /// of datagrams is written with `rel=0` alone, and its widest text is the widest end a link
    /// reports. Turned red by a bound shorter than a text the writer writes, by a writer that
    /// writes a key at its default, or by a locator of datagrams written as a streamed one.
    #[cfg(feature = "quic")]
    #[test]
    fn a_quic_locator_is_its_own_kind_and_its_widest_text_is_written_whole() {
        use super::{
            quic_ends, quic_ends_fit, FixedText, LONGEST_QUIC_ADDRESS_LEN, LONGEST_QUIC_ENDS_LEN,
            LONGEST_QUIC_LOCATOR_LEN,
        };
        use core::net::{Ipv6Addr, SocketAddrV6};
        use wz_session_core::locator::{QuicCarriage, QuicStreamChoice, QuicStreams};
        let at = SocketAddr::from(([192, 0, 2, 1], 7447));
        let plain = Locator::quic(at, QuicStreams::DEFAULT);
        assert_eq!(plain.kind(), LocatorKind::Quic);
        assert_eq!(plain.as_ip(), None);
        assert_eq!(plain.text().finish(), Ok("quic/192.0.2.1:7447"));
        let widest = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(
                0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff,
            ),
            65535,
            0,
            u32::MAX,
        ));
        let streams = QuicStreams {
            multistream: QuicStreamChoice::Disabled,
            mixed_rel: QuicStreamChoice::Auto,
        };
        let text = Locator::quic(widest, streams).text();
        assert_eq!(
            text.finish().map(str::len),
            Ok(LONGEST_QUIC_LOCATOR_LEN),
            "{:?}",
            text.finish()
        );
        assert_eq!(
            Locator::quic(widest, QuicStreams::DEFAULT)
                .text()
                .finish()
                .map(str::len),
            Ok(LONGEST_QUIC_ADDRESS_LEN)
        );
        let datagrams = Locator::quic_carrying(at, QuicCarriage::Datagrams);
        assert_eq!(datagrams.kind(), LocatorKind::Quic);
        assert_eq!(datagrams.text().finish(), Ok("quic/192.0.2.1:7447?rel=0"));
        assert_eq!(
            Locator::quic_carrying(widest, QuicCarriage::Datagrams)
                .text()
                .finish()
                .map(str::len),
            Ok(LONGEST_QUIC_ENDS_LEN)
        );
        let mut end = FixedText::<LONGEST_QUIC_ENDS_LEN>::new();
        quic_ends(true, widest, widest).write_src(&mut end);
        assert_eq!(end.finish().map(str::len), Ok(LONGEST_QUIC_ENDS_LEN));
        assert!(quic_ends_fit(false, at, at));
        assert!(quic_ends_fit(true, at, at));
    }

    /// A unixsock-stream locator is its own kind and no IP locator, and the longest path it holds
    /// is written whole in the text its locator is written in: the scheme, a `/` and the path,
    /// the absolute path's own `/` kept. Turned red by a bound shorter than the text, or a
    /// writer that drops a slash.
    #[cfg(feature = "unixsock-stream")]
    #[test]
    fn a_unixsock_locator_is_its_own_kind_and_its_longest_text_is_written_whole() {
        extern crate std;
        use super::{
            UnixsockLocator, UnixsockPath, LONGEST_UNIXSOCK_LOCATOR_LEN, UNIXSOCK_PATH_LEN,
        };
        let at = Locator::UnixsockStream(UnixsockLocator {
            path: UnixsockPath::new("/tmp/wz.sock").expect("a short path"),
        });
        assert_eq!(at.kind(), LocatorKind::UnixsockStream);
        assert_eq!(at.as_ip(), None);
        assert_eq!(
            at.as_unixsock_stream().map(|at| at.path),
            UnixsockPath::new("/tmp/wz.sock")
        );
        assert_eq!(at.text().finish(), Ok("unixsock-stream//tmp/wz.sock"));
        let longest = std::string::String::from("a").repeat(UNIXSOCK_PATH_LEN);
        let widest = Locator::UnixsockStream(UnixsockLocator {
            path: UnixsockPath::new(&longest).expect("the longest path a row holds"),
        });
        assert_eq!(
            widest.text().finish().map(str::len),
            Ok(LONGEST_UNIXSOCK_LOCATOR_LEN)
        );
        assert_eq!(
            LONGEST_UNIXSOCK_LOCATOR_LEN,
            wz_session_core::caps::MAX_LOCATOR_LEN
        );
        assert!(UnixsockPath::new(&std::format!("{longest}a")).is_none());
        assert!(UnixsockPath::new("").is_none());
    }

    /// A vsock locator is its own kind and no IP locator, written as its scheme and two numbers,
    /// the widest of them as long as the bound says. Turned red by a bound shorter than the
    /// widest text, or a writer that writes a name of the kernel's where its number is.
    #[cfg(feature = "vsock")]
    #[test]
    fn a_vsock_locator_is_its_own_kind_and_its_widest_text_is_written_whole() {
        use super::{VsockLocator, LONGEST_VSOCK_LOCATOR_LEN};
        let at = Locator::Vsock(VsockLocator { cid: 1, port: 7447 });
        assert_eq!(at.kind(), LocatorKind::Vsock);
        assert_eq!(at.as_ip(), None);
        assert_eq!(at.as_vsock(), Some(VsockLocator { cid: 1, port: 7447 }));
        assert_eq!(at.text().finish(), Ok("vsock/1:7447"));
        let widest = Locator::Vsock(VsockLocator {
            cid: u32::MAX,
            port: u32::MAX,
        });
        assert_eq!(widest.text().finish(), Ok("vsock/4294967295:4294967295"));
        assert_eq!(
            widest.text().finish().map(str::len),
            Ok(LONGEST_VSOCK_LOCATOR_LEN)
        );
    }
}
