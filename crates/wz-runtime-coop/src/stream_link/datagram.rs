// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The datagram framing of the session's one link flow (`Framing::Datagram`): a link over
//! a datagram socket is the flow every link is ([`StreamFlow`]), its unit a datagram whole, read
//! into its receive buffer as a stream's batch is and handed over from there, and its frames built
//! in its ring as a stream's are, each sent as one datagram.
//!
//! The link has one peer, fixed once known ([`PeerBinding`]): an initiator's from its dial, an
//! acceptor's from the first `InitSyn` it takes. Every send goes to it, and the session reads its
//! datagrams only; what anyone else sends is discarded and counted ([`StreamFlow::foreign`]). UDP is
//! connectionless, so the link opens and closes nothing of its own: the zenoh handshake and Close
//! frame are the session's open and close. What only a datagram link does is here, each part the
//! arm of the flow's body that its framing reads.

use core::cell::Cell;
use core::ffi::c_int;
use core::mem::MaybeUninit;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::num::NonZeroU32;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::datagram_peer::{ForeignCounts, PeerBinding};
use wz_session_core::link::records::TxLane;
#[cfg(wz_datagram_close_waits)]
use wz_session_core::link::CloseWait;
#[cfg(wz_room_promises)]
use wz_session_core::link::RoomPermit;
#[cfg(feature = "keeps-rest")]
use wz_session_core::link::SESSION_KEEPS_REFUSED;
use wz_session_core::link::{
    Carried, LinkDropCause, LinkEnds, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxLent,
    TxSlot, DEFAULT_LINK_MTU,
};
use wz_session_core::qos::Priority;
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(wz_datagram_close_waits)]
use super::{close_ended, CLOSE_ENDED, CLOSE_LINGER_US, CLOSE_UNTIMED};
use super::{Behind, FlowKind, Reading, StreamFlow};
#[cfg(wz_sends_wait)]
use crate::atomic::AtomicU32;
#[cfg(wz_datagram_close_waits)]
use crate::atomic::AtomicU8;
#[cfg(any(wz_sends_wait, wz_datagram_close_waits))]
use crate::atomic::Ordering;
use crate::erased_socket::{
    AnySide, Carry, DatagramSide, ErasedSocket, HoldsSocket, PlacedSockets, SocketFault,
};
use crate::link_storage::{RxRegion, TxRegion};
#[cfg(any(test, wz_readers_wait))]
use crate::look_gate::LookGate;
use crate::read_right::ReadRight;
#[cfg(any(test, wz_readers_wait))]
use crate::session_drive::WalkedBy;
use crate::session_drive::{AfterUnit, HeldUnit, LinkProto, PostedRead};
#[cfg(wz_datagram_close_waits)]
use crate::session_drive::{CloseClock, CloseTurn, CLOSE_OVER_US};
use crate::udp_link::{
    datagram_of, ends_fit, power_of_two_within, DatagramSocket, OnDatagram, Received,
    SERVICE_WAIT_MS,
};

/// The most a sender that asks for room as `wait` says may wait, in microseconds.
#[cfg(any(
    wz_sends_wait,
    feature = "app-link",
    feature = "fragment-pacing",
    feature = "keeps-rest"
))]
pub(super) const fn most_us(wait: RoomWait) -> u64 {
    match wait {
        RoomWait::Drop { wait_us } | RoomWait::Block { wait_us } => wait_us,
    }
}

/// What a link over a datagram socket keeps beside what every link keeps: the peer it is bound to
/// and what it counts of the datagrams it discards, and how long it waits for a datagram. Its
/// socket's failures are kept where a stream's are (`StreamFlow::error`).
pub struct DatagramPeer {
    binding: PeerBinding<SocketAddr>,
    /// Whom the link sends to, which says whose datagrams it may be handed and who keeps a batch
    /// its socket has no room for.
    sends: SendsTo,
    /// Whether a walk whose reader waits on the socket next looks behind the datagram it took
    /// ([`StreamFlow::looks_behind`]).
    #[cfg(any(test, wz_readers_wait))]
    looks: Cell<BehindGate>,
    /// The longest this link may wait for a datagram when its session has nothing due sooner, in
    /// milliseconds: never below [`SERVICE_WAIT_MS`], the default and the tick the loop has always
    /// slept. The image raises it ([`StreamFlow::with_idle_wait_ms`]) only when this link is the
    /// one thing its loop waits on, because another session's socket is not looked at while this
    /// one blocks. Never naught, so a link over a place of both flows tells its kind by it.
    idle_wait_ms: NonZeroU32,
    /// The receive timeout the socket is armed with now, as the power of two of its milliseconds:
    /// every one a link arms is one.
    armed_wait: Cell<u8>,
    /// How long the datagram the link sends next may wait for its socket's room, in microseconds:
    /// what its sender may spend and has not, told as the link answered it for room
    /// ([`StreamFlow::datagram_room`]). None for a datagram whose sender asked for none, a JOIN's
    /// or a KeepAlive's among them. A word, as two threads' sends may reach it.
    #[cfg(wz_sends_wait)]
    room_wait_us: AtomicU32,
    /// The frames the link keeps for the pacing of its fragments (`fragment-pacing`).
    #[cfg(feature = "fragment-pacing")]
    pub(super) paced: super::paced::Paced,
    /// The session's Close, while it waits for the socket's room.
    #[cfg(wz_datagram_close_waits)]
    pub(super) close: KeptClose,
}

/// The most bytes of a Close a datagram link writes: a stream's, and the tag behind it that says which
/// link's it is.
#[cfg(wz_datagram_close_waits)]
const KEPT_CLOSE_BYTES: usize = {
    #[cfg(feature = "datagram-close-tag")]
    let tag = wz_session_core::link_tag::LINK_TAG_MAX_BYTES;
    #[cfg(not(feature = "datagram-close-tag"))]
    let tag = 0;
    super::CLOSE_MOST + tag
};

/// What a datagram link keeps of its close: the session's Close, where the socket had no room for it
/// or for a datagram ahead of it, and when the close gives up on that room. Written by whoever closes
/// the link, which nothing is sent on beside.
#[cfg(wz_datagram_close_waits)]
pub(super) struct KeptClose {
    /// On its closer's clock, as a stream's close keeps its own: `CLOSE_UNTIMED` while no turn found
    /// something to wait for, `CLOSE_ENDED` once the close gave up.
    due_us: Cell<u64>,
    bytes: Cell<[u8; KEPT_CLOSE_BYTES]>,
    /// How many of the bytes the Close has: none where none is kept. A word, as what the link waits for
    /// is read with nothing held (`StreamFlow::room_wait`).
    len: AtomicU8,
}

#[cfg(wz_datagram_close_waits)]
impl KeptClose {
    const fn new() -> Self {
        Self {
            due_us: Cell::new(CLOSE_UNTIMED),
            bytes: Cell::new([0; KEPT_CLOSE_BYTES]),
            len: AtomicU8::new(0),
        }
    }

    /// Whether a Close waits for the socket's room: asked by whoever waits for that room from outside
    /// the session, in the builds that have one (`StreamFlow::room_wait`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(super) fn waits(&self) -> bool {
        self.len.load(Ordering::Acquire) != 0
    }

    /// Keep `close`: whether it is no longer than one is.
    fn keep(&self, close: &[u8]) -> bool {
        let mut bytes = [0; KEPT_CLOSE_BYTES];
        let (Some(to), Ok(len)) = (bytes.get_mut(..close.len()), u8::try_from(close.len())) else {
            return false;
        };
        to.copy_from_slice(close);
        self.bytes.set(bytes);
        self.len.store(len, Ordering::Release);
        true
    }

    /// Whether the close gave up on the socket's room.
    #[cfg(feature = "keeps-rest")]
    fn gave_up(&self) -> bool {
        close_ended(self.due_us.get())
    }
}

/// Whom a link of datagrams sends to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SendsTo {
    /// The peer a dial named, whose socket a stack that connects has connected to it
    /// ([`DatagramSocket::CONNECTS`]).
    Dialled,
    /// Whoever first opens a session with it. Its socket is never connected, whatever its type, so
    /// it judges every source it takes.
    Opener,
    /// A group's members.
    #[cfg(wz_group_links)]
    Group,
}

/// How a link of datagrams looks behind the one it took, where its reader's next wait would tell the
/// same: at every one while there are more, and at one in 128 while each comes alone. A look that finds
/// none is one call of the stack's, and so is the wait each datagram of a burst costs until the next
/// look, which come to no more than the looks the datagrams before it were spared: the doublings
/// end where the byte that counts them does.
#[cfg(any(test, wz_readers_wait))]
type BehindGate = LookGate<u8, 7>;

/// What becomes of a datagram the socket has no room for.
#[cfg(any(wz_sends_wait, wz_batches_wait, wz_datagram_close_waits))]
pub(super) const NO_ROOM: LinkSendOutcome = LinkSendOutcome::Dropped(LinkDropCause::NoRoom);

/// The tick a datagram link waits for a datagram ([`SERVICE_WAIT_MS`]), as its idle wait. A
/// build whose tick is naught does not compile, so the arm that takes the least tick is never met.
const TICK_MS: NonZeroU32 = match NonZeroU32::new(SERVICE_WAIT_MS as u32) {
    Some(tick) => tick,
    None => NonZeroU32::MIN,
};
const _: () = assert!(
    (SERVICE_WAIT_MS as u32).is_power_of_two(),
    "the service tick is a power of two of milliseconds, as every wait a link arms is"
);

/// The power of two `ms` is, one of the waits a link arms its socket with.
const fn power_of(ms: c_int) -> u8 {
    ms.trailing_zeros() as u8
}

impl DatagramPeer {
    /// The part of a link whose replies go to `peer`, or, with none, to whoever first opens a
    /// session with it.
    pub(super) fn new(peer: Option<SocketAddr>) -> Self {
        Self {
            binding: match peer {
                Some(peer) => PeerBinding::dialled(peer),
                None => PeerBinding::accepting(),
            },
            sends: match peer {
                Some(_) => SendsTo::Dialled,
                None => SendsTo::Opener,
            },
            #[cfg(any(test, wz_readers_wait))]
            looks: Cell::default(),
            idle_wait_ms: TICK_MS,
            armed_wait: Cell::new(power_of(SERVICE_WAIT_MS)),
            #[cfg(wz_sends_wait)]
            room_wait_us: AtomicU32::new(0),
            #[cfg(feature = "fragment-pacing")]
            paced: super::paced::Paced::new(),
            #[cfg(wz_datagram_close_waits)]
            close: KeptClose::new(),
        }
    }

    /// The same part, of a link whose peer is a group (`Opening::of_group`).
    #[cfg(wz_group_links)]
    pub(super) fn of_group(self) -> Self {
        Self {
            sends: SendsTo::Group,
            ..self
        }
    }

    /// Whether a send of the link waits for its socket's room: one of a link that keeps no datagram
    /// the socket had no room for.
    #[cfg(wz_sends_wait)]
    fn waits_in_send(&self) -> bool {
        #[cfg(feature = "fragment-pacing")]
        let keeps = self.paced.holds();
        #[cfg(not(feature = "fragment-pacing"))]
        let keeps = false;
        !keeps
    }

    /// Whether the link owes its stack a write while its socket has no room for a datagram it
    /// refused, so whoever waits for that room waits on the socket: a unicast link's, over a socket
    /// that says when it has some. A group's is waited for by its own senders, and a link that
    /// keeps what its socket refused itself owes it as long as it does.
    #[cfg(feature = "keeps-rest")]
    fn owes_room(&self) -> bool {
        #[cfg(wz_group_links)]
        if self.sends == SendsTo::Group {
            return false;
        }
        #[cfg(wz_sends_wait)]
        let waits = self.waits_in_send();
        #[cfg(not(wz_sends_wait))]
        let waits = false;
        waits
    }

    /// Whether the session's send place keeps a batch the socket has no room for, and offers it
    /// again (`SESSION_KEEPS_REFUSED`).
    #[cfg(feature = "keeps-rest")]
    fn kept_in_place(&self) -> bool {
        SESSION_KEEPS_REFUSED && self.owes_room()
    }

    /// Let the sends that follow wait for the socket's room, `left_us` at most between them, and
    /// answer how long they may.
    #[cfg(wz_sends_wait)]
    pub(super) fn let_wait(&self, left_us: u64) -> u32 {
        if !self.waits_in_send() {
            return 0;
        }
        let left_us = u32::try_from(left_us).unwrap_or(u32::MAX);
        self.room_wait_us.store(left_us, Ordering::Relaxed);
        left_us
    }

    /// How long the sends that follow may wait yet ([`Self::let_wait`]).
    #[cfg(wz_sends_wait)]
    pub(super) fn may_wait_us(&self) -> u32 {
        self.room_wait_us.load(Ordering::Relaxed)
    }

    /// What the link over `socket` reports of itself, read once as it is made, so a rule reads a
    /// field and not the stack: the NICs that hold the address the link answers its peer from, or
    /// the socket's own for a link with no peer yet, held to the build's bounds, which a stack
    /// lowers to the runtime's (`StreamFlow::hold_interfaces_to`).
    #[cfg(feature = "link-interfaces")]
    pub(super) fn subject<P: PlacedSockets, C: CellFlag>(
        &self,
        socket: &ErasedSocket<P, C, DatagramSide>,
    ) -> wz_session_core::link::LinkSubject {
        let local = match self.binding.peer() {
            Some(peer) => socket.local_toward(peer),
            None => socket.local(),
        };
        // The socket names its kind where a build has more than `udp/` (`DatagramSocket::LINK`);
        // a build without `dtls` has `udp/` alone.
        #[cfg(any(feature = "dtls", feature = "raweth"))]
        let kind = socket.datagram_link().kind;
        #[cfg(not(any(feature = "dtls", feature = "raweth")))]
        let kind = LinkProto::Udp.kind();
        wz_session_core::link::LinkSubject::ip(
            kind,
            wz_session_core::link::InterfaceNames::collect(
                wz_session_core::link::InterfaceBounds::BUILD,
                |each| local.is_some_and(|local| socket.interfaces_of(local.ip(), each)),
            ),
        )
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<P: PlacedSockets> StreamFlow<P> {
    /// An acceptor's link: no peer until the first `InitSyn` it takes names one. Each link of this
    /// block is one the build cannot open ([`LinkOpenError::Unsupported`]) where the place holds
    /// no datagram socket of the socket's type.
    pub fn acceptor<S: DatagramSocket + 'static>(socket: S) -> Result<Self, LinkOpenError> {
        Self::acceptor_with_capacity(socket, crate::udp_link::UDP_RX_CAPACITY)
    }

    /// An initiator's link: replies and first sends go to `peer`.
    pub fn initiator<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
    ) -> Result<Self, LinkOpenError> {
        Self::initiator_with_capacity(socket, peer, crate::udp_link::UDP_RX_CAPACITY)
    }

    /// [`Self::acceptor_with_capacity`] that also lends the session the slots of `tx` to encode its
    /// frames into.
    pub fn acceptor_with_buffers<S: DatagramSocket + 'static>(
        socket: S,
        rx_capacity: usize,
        tx: TxRegion,
    ) -> Result<Self, LinkOpenError> {
        Self::acceptor_in(socket, RxRegion::own(alloc::vec![0u8; rx_capacity]), tx)
    }

    /// [`Self::initiator_with_capacity`] that also lends the session the slots of `tx` to encode
    /// its frames into.
    pub fn initiator_with_buffers<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
        rx_capacity: usize,
        tx: TxRegion,
    ) -> Result<Self, LinkOpenError> {
        Self::initiator_in(
            socket,
            peer,
            RxRegion::own(alloc::vec![0u8; rx_capacity]),
            tx,
        )
    }

    /// An acceptor's link whose receive buffer holds `rx_capacity` bytes: what a node that runs
    /// several links at once sizes to the batch it negotiates, rather than to the zenoh preset's
    /// MTU ([`crate::udp_link::UDP_RX_CAPACITY`]). A datagram longer than that is told cut by the
    /// socket and refused whole ([`ForeignCounts::cut`]). It lends its session the slots it needs,
    /// each of the receive buffer's length ([`TxRegion::for_link`]).
    pub fn acceptor_with_capacity<S: DatagramSocket + 'static>(
        socket: S,
        rx_capacity: usize,
    ) -> Result<Self, LinkOpenError> {
        Self::acceptor_in(
            socket,
            RxRegion::own(alloc::vec![0u8; rx_capacity]),
            TxRegion::for_link(0, 0, rx_capacity),
        )
    }

    /// [`Self::initiator`] with a receive buffer of `rx_capacity` bytes.
    pub fn initiator_with_capacity<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
        rx_capacity: usize,
    ) -> Result<Self, LinkOpenError> {
        Self::initiator_in(
            socket,
            peer,
            RxRegion::own(alloc::vec![0u8; rx_capacity]),
            TxRegion::for_link(0, 0, rx_capacity),
        )
    }
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// An acceptor's link over the receive buffer `rx_buf`, building its frames in `tx`: no peer
    /// until the first `InitSyn` it takes names one.
    pub fn acceptor_in<S: DatagramSocket + 'static>(
        socket: S,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Result<Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        Self::with_peer(socket, None, rx_buf, tx)
    }

    /// An initiator's link over the receive buffer `rx_buf`, building its frames in `tx`: replies
    /// and first sends go to `peer`.
    pub fn initiator_in<S: DatagramSocket + 'static>(
        socket: S,
        peer: SocketAddr,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Result<Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        Self::with_peer(socket, Some(peer), rx_buf, tx)
    }

    /// [`Self::initiator_in`] when `peer` is known, [`Self::acceptor_in`] when it is not: what a
    /// stack that opens both from one body asks. A link the build cannot open
    /// ([`LinkOpenError::Unsupported`]) where the place holds no datagram socket of its type.
    pub(crate) fn with_peer<S: DatagramSocket + 'static>(
        socket: S,
        peer: Option<SocketAddr>,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Result<Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        let mut place = MaybeUninit::uninit();
        Self::with_peer_in(&mut place, socket, peer, rx_buf, tx)?;
        // SAFETY: `with_peer_in` wrote every field of the link in `place`.
        Ok(unsafe { place.assume_init() })
    }

    /// [`Self::with_peer`] written field by field in `place`, where the link stays: a stack that
    /// opens the link in a cell or a slot writes it there, and no whole link is built in its frame
    /// and moved there. Only through [`DatagramSocket::kept_by`], so never over a socket type with
    /// no value. `place` is overwritten without dropping what it held.
    pub(crate) fn with_peer_in<S: DatagramSocket + 'static>(
        place: &mut MaybeUninit<Self>,
        socket: S,
        peer: Option<SocketAddr>,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Result<&mut Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        let socket =
            S::kept_by(socket, ErasedSocket::datagram).ok_or(LinkOpenError::Unsupported)?;
        Ok(Self::erased_datagram_in(place, socket, peer, rx_buf, tx))
    }

    /// [`Self::with_peer_in`] over a datagram socket already held as a link holds its socket: a
    /// stack that places the link only once the socket is held writes it with this.
    pub(crate) fn erased_datagram_in(
        place: &mut MaybeUninit<Self>,
        socket: ErasedSocket<P, C, AnySide>,
        peer: Option<SocketAddr>,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> &mut Self {
        Self::kind_in(place, socket, rx_buf, 0, tx, |at| {
            at.write(FlowKind::datagram(DatagramPeer::new(peer)))
        })
    }

    /// Let this link wait up to `ms` milliseconds for a datagram when its session has nothing due
    /// sooner (see `SessionDatagramLink::service_within`). Said by the image, and only when this
    /// link is the one thing its loop waits on: a loop that serves several sessions would not look
    /// at the others' sockets for that long. A value below the tick is the tick; a stream link
    /// waits as its stream does, and is left as it is.
    #[must_use]
    pub fn with_idle_wait_ms(mut self, ms: u32) -> Self {
        self.set_idle_wait_ms(ms);
        self
    }

    /// [`Self::with_idle_wait_ms`] where the link lies.
    pub fn set_idle_wait_ms(&mut self, ms: u32) {
        if let FlowKind::Datagram(peer) = &mut self.kind {
            // Half of `c_int`'s range, so that rounding down to a power of two stays inside it.
            P::Datagrams::held_mut(peer).idle_wait_ms =
                NonZeroU32::new(ms.clamp(TICK_MS.get(), (c_int::MAX / 2) as u32))
                    .unwrap_or(TICK_MS);
        }
    }

    /// The datagram part of the link, where it is a datagram socket's: none for a stream's, and
    /// none built where the place holds no datagram socket ([`PlacedSockets::Datagrams`]).
    #[inline(always)]
    pub(super) fn datagram(&self) -> Option<&DatagramPeer> {
        match &self.kind {
            FlowKind::Datagram(peer) => Some(P::Datagrams::held(peer)),
            FlowKind::Stream(_) => None,
        }
    }

    /// The link's socket read as the datagram socket it is: asked only where [`Self::datagram`]
    /// answered, so the type the place names for datagrams is read with no table between.
    #[inline(always)]
    pub(super) fn datagram_socket(&self) -> &ErasedSocket<P, C, DatagramSide> {
        debug_assert!(self.datagram().is_some());
        // SAFETY: asked only of a link framed as a datagram's, which its maker made over a
        // datagram socket (`Self::with_peer_in`).
        unsafe { self.socket.as_side() }
    }

    /// Whether the link is over a datagram socket.
    pub fn is_datagram(&self) -> bool {
        self.datagram().is_some()
    }

    /// Whether what either end sends over the link may be lost untold
    /// (`SessionDatagramLink::loses_untold`): a datagram socket's.
    pub(crate) fn loses_untold(&self) -> bool {
        self.is_datagram()
    }

    /// The peer every send goes to, once one is known; none for a stream's link.
    pub fn peer(&self) -> Option<SocketAddr> {
        self.datagram().and_then(|peer| peer.binding.peer())
    }

    /// The datagrams this link has discarded, by why: not its peer's, or cut to its receive buffer.
    /// A stream's link discards none.
    pub fn foreign(&self) -> ForeignCounts {
        self.datagram()
            .map_or_else(ForeignCounts::default, |peer| peer.binding.foreign())
    }

    /// The address the link's own end is named by toward `peer` (`DatagramSocket::local_toward`). A
    /// link holds a datagram socket alone, whose table always names its address; the unspecified
    /// address stands for none.
    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        self.datagram_socket()
            .local_toward(peer)
            .unwrap_or(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
    }

    /// Arm the socket's receive timeout at `ms` if it is not already. `false` when the socket
    /// cannot be armed at that value.
    fn arm(&self, peer: &DatagramPeer, ms: c_int) -> bool {
        let power = power_of(ms);
        if peer.armed_wait.get() == power {
            return true;
        }
        let took = self.datagram_socket().set_receive_timeout(ms);
        if took {
            peer.armed_wait.set(power);
        }
        took
    }

    /// Whether the session reads `datagram`, taken from `from`. What the binding does not admit (a
    /// stranger's datagram, another source's `InitSyn`, anything before an accepting link's first
    /// `InitSyn`) is counted ([`Self::foreign`]) and the caller discards it; the socket is this
    /// link's alone, so nothing it discards is anyone else's.
    // Out of line: the one body of every read that takes a datagram, the receive's
    // (`Self::next_admitted`), the lending one's (`Self::receive_lent`) and the wait's that reads
    // as it waits (`Self::wait_for_datagram`).
    #[inline(never)]
    fn admit(&self, peer: &DatagramPeer, from: SocketAddr, datagram: &[u8]) -> bool {
        // A socket the dial connected is handed its peer's datagrams alone: the stack dropped
        // every other source, so there is none to judge or count here. An accepting link's socket
        // of the same type is not connected: it binds to its first `InitSyn`'s source below.
        if P::DATAGRAM.is_some_and(|one| one.connects()) && peer.sends != SendsTo::Opener {
            return true;
        }
        // An accepting link takes the first `InitSyn`'s source as its peer: one whose locator the
        // build's pair of locators does not hold is not taken, so no session stands on a link it
        // cannot name.
        if peer.binding.peer().is_none()
            && !ends_fit(LinkProto::Udp, || self.local_toward(from), from)
        {
            return false;
        }
        peer.binding.admit(from, datagram).is_taken()
    }

    /// Whether the session reads `got`, just received into `buf`: a datagram cut to the buffer is
    /// counted and none of it is read (a frame cut short would be read as another), and a whole
    /// one is the binding's to judge ([`Self::admit`]).
    fn admit_whole(&self, peer: &DatagramPeer, got: Received, buf: &[u8]) -> bool {
        if got.cut {
            peer.binding.count_cut();
            return false;
        }
        self.admit(peer, got.from, datagram_of(buf, got.len))
    }

    /// The next datagram the stack has queued that the binding admits, in `buf`, a buffer of a
    /// pool where `pooled`: its length, or `Ok(None)` when nothing the session reads is queued.
    /// An empty datagram is passed over as an empty batch of a stream is: it carries no unit.
    pub(super) fn next_admitted(
        &self,
        peer: &DatagramPeer,
        mut right: ReadRight<'_>,
        buf: &mut [u8],
        pooled: bool,
    ) -> Result<Option<usize>, SocketFault> {
        loop {
            let Some(got) = self.recv_room(right.lend(), buf, pooled)? else {
                return Ok(None);
            };
            if self.admit_whole(peer, got, buf) && got.len > 0 {
                return Ok(Some(got.len));
            }
        }
    }

    /// Receive one datagram into `buf`, the link's receive buffer, as its stack receives: one
    /// queued now, or, for a socket whose receives complete into the buffer, one a receive posted
    /// there completed with. A buffer of a pool (`pooled`) is received into in the call: a
    /// receive posted into it would keep it the link's for as long as its peer is quiet, so a pool
    /// smaller than its links would leave the rest none to receive with.
    #[inline(always)]
    fn recv_room(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
        pooled: bool,
    ) -> Result<Option<Received>, SocketFault> {
        let socket = self.datagram_socket();
        if socket.completes_into_buffer() && !pooled {
            // SAFETY: a receive is posted only here, into the front of a buffer of the link's own,
            // which it never gives back: the receive reads a datagram only into a buffer that
            // holds nothing of its own (its front reads none there, `StreamFraming::front`), and
            // ends with nothing in it when the receive is still under way, so the next receive
            // comes back here with the same buffer whole; nothing is kept in it (a datagram is
            // kept only once one was lent, which leaves none posted) and the wait reads nothing
            // into it (`Self::wait_for_datagram`). The receive buffer is dropped after the socket
            // (the field order of `StreamFlow`), and the stack that made the link lent a buffer
            // that lies apart from it (`DatagramSocket::COMPLETES_INTO_BUFFER`).
            unsafe { socket.recv_posted_by(right, buf) }
        } else {
            socket.try_recv_by(right, buf)
        }
    }

    /// The socket failed a receive with `fault`: kept where it ends the link, for the link to
    /// report and to read its end from (`StreamFlow::lost`). One the link outlives is not: kept
    /// first, it would hide the failure that ends the link later.
    pub(super) fn receive_failed(&self, fault: SocketFault) {
        if fault.lost.is_some() {
            self.error.set(fault);
        }
    }

    /// The next unit of a link whose socket lends each datagram where it queued it
    /// ([`DatagramSocket::lend_recv`]): the head of the queue where the binding admits it, passed
    /// over and taken off the queue where it does not. It stays at the head, unchanged, until the
    /// session is done with it ([`Self::lent_over`]); one the session kept is handed again
    /// unjudged.
    pub(super) fn receive_lent(&self, peer: &DatagramPeer) -> Option<HeldUnit> {
        let mut kept = self.rx.behind.replace(Behind::Unread).whole();
        loop {
            let mut unit = None;
            let read = self.datagram_socket().lend_recv(OnDatagram::new(
                &mut |datagram: &[u8], from: SocketAddr| {
                    if !core::mem::take(&mut kept) && !self.admit(peer, from, datagram) {
                        return true;
                    }
                    // SAFETY: a socket keeps the datagram its reader is not done with where it
                    // lies, unchanged (`DatagramSocket::lend_recv`), and `lent_over` alone answers
                    // it is done with this one.
                    unit = Some(unsafe { HeldUnit::at(datagram, 0) });
                    false
                },
            ));
            match read {
                Ok(true) if unit.is_none() => {}
                Ok(_) => {
                    self.rx.out.set(unit.is_some());
                    return unit;
                }
                Err(fault) => {
                    self.receive_failed(fault);
                    return None;
                }
            }
        }
    }

    /// The session is done with the datagram [`Self::receive_lent`] handed it: it is taken off the
    /// queue it heads, or kept there, to be handed again.
    pub(super) fn lent_over(&self, after: AfterUnit) {
        if after == AfterUnit::Keep {
            self.rx.behind.set(Behind::Whole);
            return;
        }
        let taken = self
            .datagram_socket()
            .lend_recv(OnDatagram::new(&mut |_: &[u8], _: SocketAddr| true));
        if let Err(fault) = taken {
            self.receive_failed(fault);
        }
        self.rx.behind.set(Behind::PartMore);
    }

    /// Wait on the socket for a datagram, for as long as it is armed to wait.
    ///
    /// On a socket whose reads time out, the wait is the read: the datagram is taken into the
    /// receive buffer in the same call that waited for it and held there whole for the receive
    /// that follows (`Behind::Whole`), so a datagram crosses the stack once, as it does for
    /// zenoh-pico. Otherwise `poll` waits and the receive reads.
    fn wait_for_datagram(&self, peer: &DatagramPeer) {
        let socket = self.datagram_socket();
        // A socket whose receives complete into the buffer is not read here: the buffer may hold a
        // receive it posted, which the next receive takes.
        // Nor is one that lends its datagrams where it queued them: the link has no buffer to read
        // into, and the next receive reads the queue.
        if socket.completes_into_buffer() || socket.lends_in_place() || !socket.times_out() {
            self.wait_for_input(self.datagram_socket());
            return;
        }
        // A datagram ahead lies where a read would be written.
        if self.rx.behind.get().whole() {
            return;
        }
        // The buffer holds the unit the session holds; a wait asked for meanwhile (the loop does
        // not) falls back to `poll`, which needs no buffer.
        let Some(mut reading) = self.free_reading() else {
            socket.wait_readable(SERVICE_WAIT_MS);
            return;
        };
        let Reading { buf, right } = &mut *reading;
        // A link of a pool that holds no buffer and finds none free waits by `poll` too.
        let Some((bytes, holders)) = buf.bytes_watched() else {
            socket.wait_readable(SERVICE_WAIT_MS);
            return;
        };
        let pooled = holders.is_some();
        let mut ahead = false;
        match socket.recv_waiting_by(right.lend(), bytes) {
            Ok(Some(got)) => {
                if self.admit_whole(peer, got, bytes) && got.len > 0 {
                    self.rx.spent.set(0);
                    self.rx.held.set(got.len);
                    self.rx.behind.set(Behind::Whole);
                    ahead = true;
                }
            }
            Ok(None) => {}
            Err(fault) => self.receive_failed(fault),
        }
        // A wait that left no datagram for the next receive leaves the buffer to its pool.
        if pooled && !ahead {
            buf.idle();
        }
    }

    /// The service of a datagram link ([`StreamFlow::service`]): the tick's wait for a datagram.
    pub(super) fn serve_datagram(&self, peer: &DatagramPeer) {
        // A link its owner waits on reads what is queued and does not wait here.
        if self.rx.owner_waits {
            return;
        }
        // A datagram the session kept, its read stopped part-way, is input the next step reads
        // at once: a wait for the socket would hold it up by the tick for nothing.
        if self.rx.behind.get().whole() {
            return;
        }
        // The loop's thread owes the network stack the CPU while it has nothing to do. It gives
        // it by waiting for the socket, so a datagram is taken the moment it is queued, and a
        // quiet socket costs one millisecond, which is what bounds the loop's timers.
        //
        // A longer wait armed by `serve_datagram_within` is put back to the tick first: whoever
        // asks for the service asks for the tick.
        if !self.arm(peer, SERVICE_WAIT_MS) {
            self.wait_for_input(self.datagram_socket());
            return;
        }
        self.wait_for_datagram(peer);
    }

    /// The service of a datagram link within `max_wait_us` (`SessionDatagramLink::service_within`).
    pub(super) fn serve_datagram_within(&self, peer: &DatagramPeer, max_wait_us: u64) {
        // Something is due now (a deadline, a query left for the application's layer): a wait
        // of the tick would be the whole of what the thing costs. The receive that follows reads
        // what is queued without waiting. A link its owner waits on never waits here.
        if max_wait_us == 0 || self.rx.owner_waits {
            return;
        }
        // The most this link may wait: what its session has due, and what its image allows. At
        // or below the tick it is the tick, which is every link that has not been given more.
        // The socket's receive timeout is said in milliseconds, so the time due is rounded down
        // to them here, where it is armed: the wait never ends after what is due.
        let want = (max_wait_us / 1000).min(u64::from(peer.idle_wait_ms.get()));
        if want > SERVICE_WAIT_MS as u64 && self.datagram_socket().times_out() {
            // The timeout is armed at the largest power of two not above `want`, so a wait never
            // ends after the deadline it was computed from, and re-arming (a system call) happens
            // only when the deadline moves to another power of two: a link whose deadlines are
            // seconds away arms once, and the approach to a deadline costs one wake per halving,
            // not one per tick.
            let armed = power_of_two_within(want);
            // `idle_wait_ms` is at most half of `c_int`'s range, so the power of two is inside it.
            if self.arm(peer, armed as c_int) {
                self.wait_for_datagram(peer);
                return;
            }
        }
        // A wait of the tick, and the fallback of a socket that would not be armed for longer:
        // one call of the tick's wait serves both.
        self.serve_datagram(peer);
    }

    /// Whether the link waits longer than the tick when its session has nothing due
    /// (`SessionDatagramLink::uses_wake_budget`).
    pub(super) fn datagram_uses_wake_budget(&self, peer: &DatagramPeer) -> bool {
        // A socket that cannot be armed waits the tick whatever the budget says, and an image
        // that has not raised the idle wait asked for the tick.
        self.datagram_socket().can_set_receive_timeout() && peer.idle_wait_ms > TICK_MS
    }

    /// Whether the reader `by` finds the input behind the datagram just let go of at its next wait as
    /// well as here, and the gate that says which of the two is asked: none for a reader that says it
    /// waits on nothing, nor for a link whose socket is not its own, as a wait on one it shares with
    /// a port ends for another link's input too, and another's read takes this one's off it; nor for
    /// one that waits in its own loop, whose reader's wait names no socket. None
    /// where a receive finds what no wait on the socket would: input off the stack already, or a
    /// read posted into the link's buffer, which only a receive posts.
    #[cfg(any(test, wz_readers_wait))]
    pub(super) fn looks_behind(&self, by: WalkedBy) -> Option<&Cell<BehindGate>> {
        let peer = self.datagram().filter(|peer| {
            by.waits_next() && peer.sends != SendsTo::Opener && self.rx.owner_waits
        })?;
        let socket = self.datagram_socket();
        let unknown = self.rx.behind.get() == Behind::PartMore
            && !socket.completes_into_buffer()
            && !socket.holds_datagram();
        unknown.then_some(&peer.looks)
    }

    /// Whether a datagram waits for the next receive: one held ahead, one the socket took off the
    /// stack already or the program queued, which a link whose pool is dry does not read, or one
    /// a receive posted completed with, or whatever lies behind the last one read (`Behind::PartMore`);
    /// and whether the link has ended, which the next receive finds and no wait on its socket need.
    pub(super) fn datagram_held(&self) -> bool {
        let socket = self.datagram_socket();
        let behind = self.rx.behind.get();
        behind.whole()
            || ((behind.more() || socket.holds_datagram()) && !self.reads_none())
            || (socket.completes_into_buffer() && socket.posted_read() == PostedRead::Done)
            || self.lost().is_some()
    }

    /// The socket's send of `bytes` to the peer, as the outcome the session counts: a send with no
    /// peer yet, or one the stack refuses, is REPORTED (R2371's rule for the lwIP driver), not
    /// swallowed. The writer is gone only where the link has ended with it: the failure is kept,
    /// and the session's next read finds the link lost (`StreamFlow::lost`). One the
    /// socket had no room for is lost only once its sender's wait is spent
    /// ([`Self::sent_with_room`]).
    pub(super) fn send_datagram(&self, peer: &DatagramPeer, bytes: &[u8]) -> LinkSendOutcome {
        let Some(to) = peer.binding.peer() else {
            // Said for the write, which would otherwise read what refused another.
            #[cfg(feature = "call-cause")]
            wz_session_core::write_failure::send_refused(wz_session_core::link::LinkCause::new(
                wz_session_core::link::LinkCauseKind::Other,
                0,
            ));
            return LinkSendOutcome::Dropped(LinkDropCause::Refused);
        };
        let Err(fault) = self.datagram_socket().send_to(to, bytes) else {
            return LinkSendOutcome::Sent;
        };
        LinkSendOutcome::Dropped(match fault.lost_datagram {
            Some(loss) => loss.drop_cause(),
            None => {
                self.error.set(fault);
                LinkDropCause::WriterGone
            }
        })
    }

    /// What became of the datagram `send` sends, one the socket had no room for sent again once it
    /// has (`Self::waited_for_room`), and lost past the wait its sender may spend. The one place
    /// `send` is called, so its body, the socket's, is compiled once for each kind of send.
    #[inline(always)]
    pub(super) fn sent_with_room(
        &self,
        peer: &DatagramPeer,
        mut send: impl FnMut() -> LinkSendOutcome,
    ) -> LinkSendOutcome {
        #[cfg(wz_sends_wait)]
        {
            let mut left_us = None;
            loop {
                let sent = send();
                if sent != NO_ROOM || !self.waited_for_room(peer, &mut left_us) {
                    return sent;
                }
            }
        }
        #[cfg(not(wz_sends_wait))]
        {
            let _ = peer;
            send()
        }
    }

    /// Wait for the room the socket did not have for a datagram, and whether that is to be sent again:
    /// waited for as long as the datagram's sender may and has not (`DatagramPeer::let_wait`), or
    /// for what is left of a close of the session that stands, which `left_us` holds between the
    /// tries of one datagram, none before the first. The wait it spends is the sender's, so what the
    /// datagrams it sent wait between them is no longer. The one place a datagram's send waits, a
    /// group's and a unicast link's, over every socket: the socket itself answers at once, so no send
    /// is held by an interface that takes nothing.
    #[cfg(wz_sends_wait)]
    #[cold]
    #[inline(never)]
    fn waited_for_room(&self, peer: &DatagramPeer, left_us: &mut Option<u64>) -> bool {
        let may_us = left_us.unwrap_or_else(|| u64::from(peer.may_wait_us()));
        if may_us == 0 {
            return false;
        }
        let left = match self.wait_after_refusal(may_us) {
            (true, waited_us) => may_us.saturating_sub(waited_us),
            (false, _) => 0,
        };
        peer.let_wait(left);
        *left_us = Some(left);
        true
    }

    /// Wait `wait_us` at most, and no longer than what is left of a close of the session that stands,
    /// for the socket to have room for the datagram it refused: whether it has, and how long that took
    /// (`BoxedLinkDriver::wait_after_refusal`). A stream refuses no frame, so it waits for none.
    #[cfg(any(wz_sends_wait, wz_batches_wait))]
    #[cold]
    #[inline(never)]
    pub(crate) fn wait_after_refusal(&self, wait_us: u64) -> (bool, u64) {
        if self.datagram().is_none() {
            return (true, wait_us);
        }
        let mut waited_us = 0u64;
        loop {
            let left_us = wait_us.saturating_sub(waited_us);
            if left_us == 0 {
                return (false, waited_us);
            }
            let turn_us = self.turn_us(left_us);
            let (room, took_us) = self.datagram_socket().wait_writable(turn_us);
            // Counted at least a tick, as a stream's wait is, so a socket whose answer of room its
            // send does not bear out still spends the wait; a turn that ended for its time took it.
            let took_us = took_us.max(if room {
                super::SERVICE_WAIT_US
            } else {
                turn_us
            });
            waited_us = waited_us.saturating_add(took_us);
            if self.close_over(took_us) {
                return (false, waited_us);
            }
            if room {
                return (true, waited_us);
            }
        }
    }

    /// A frame lent to the session for a datagram: the socket writes the datagram's own headers,
    /// so the frame starts at the record's front. The socket takes a datagram whole and
    /// synchronously, so a frame leaves as it is handed back, out of the ring's turn; a session
    /// that batches holds one open beside the message it encodes next, which is why the ring
    /// holds two. An ask the ring has no room for is refused, which the lend-only profile counts
    /// rather than answering from the heap.
    pub(super) fn lend_datagram(&self, want: usize, priority: Priority) -> Option<TxLent> {
        self.tx
            .hold()
            .region()
            .lend_for(want, 0, TxLane::of(priority))
    }

    /// The frame `start .. start + len` of the reservation lent as `slot`, sent as one datagram.
    /// UDP is unreliable, and a datagram its receiver's socket has no room for is lost: the
    /// reliable channel numbers its frames and retransmits none, as upstream's does not
    /// (`io/zenoh-transport/src/common/seq_num.rs` @ `once reliability is implemented`), so the
    /// receiver reads the drop as numbers missing.
    pub(super) fn send_datagram_frame(
        &self,
        peer: &DatagramPeer,
        slot: TxSlot,
        start: usize,
        len: usize,
        carried: Carried,
    ) -> LinkSendOutcome {
        #[cfg(feature = "fragment-pacing")]
        if let Some(outcome) = self.keep_paced(peer, slot, start, len, carried) {
            return outcome;
        }
        // One the link does not keep is its sender's to answer for.
        let _ = carried;
        // Where the half is held apart from the session's lock, the wait is made with no hold of it:
        // another send, or the link's reader, takes it meanwhile.
        #[cfg(feature = "keeps-rest")]
        {
            let sent = self.send_lent(peer, slot, start, len);
            let tx = self.tx.hold();
            tx.ring_moves().abort(slot);
            if sent == NO_ROOM && peer.owes_room() && !SESSION_KEEPS_REFUSED {
                tx.note_for_room(true);
            }
            sent
        }
        #[cfg(not(feature = "keeps-rest"))]
        {
            let sent = self
                .tx
                .hold()
                .ring_moves()
                .send_now(slot, start, len, |frame| {
                    self.sent_with_room(peer, || self.send_datagram(peer, frame))
                })
                .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
            // The wait was this frame's: the next asks for its own.
            #[cfg(wz_sends_wait)]
            peer.let_wait(0);
            sent
        }
    }

    /// Send the frame `start .. start + len` of the reservation lent as `slot`, which stays lent,
    /// waiting for the socket's room as its sender may, the half held only as each try reads the
    /// frame. The wait is this frame's: the next asks for its own.
    #[cfg(any(feature = "keeps-rest", wz_batches_wait))]
    fn send_lent(
        &self,
        peer: &DatagramPeer,
        slot: TxSlot,
        start: usize,
        len: usize,
    ) -> LinkSendOutcome {
        let sent = self.sent_with_room(peer, || {
            self.tx
                .hold()
                .region()
                .read(slot, start, len, |frame| self.send_datagram(peer, frame))
                .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize))
        });
        #[cfg(wz_sends_wait)]
        peer.let_wait(0);
        sent
    }

    /// [`Self::send_datagram_frame`] of a batch its session keeps where the link cannot take it
    /// (`BoxedLinkDriver::tx_offer`): `None`, the slot still lent, where the socket has no room
    /// for it, with no wait. Where the session offers it again as its link has room
    /// ([`DatagramPeer::kept_in_place`]) its sender's wait is spent first, and the link then owes its
    /// stack a write until the session keeps
    /// none ([`Self::kept_none`]), so whoever drives it waits for that room and offers the batch
    /// again: what a socket that blocked did for a batch whose messages were answered as sent. Any
    /// other session's senders wait for that room, and the link owes the write as for a datagram it
    /// was refused.
    #[cfg(any(feature = "keeps-rest", wz_batches_wait))]
    pub(super) fn offer_datagram_frame(
        &self,
        peer: &DatagramPeer,
        slot: TxSlot,
        start: usize,
        len: usize,
        carried: Carried,
    ) -> Option<LinkSendOutcome> {
        #[cfg(feature = "fragment-pacing")]
        if let Some(outcome) = self.keep_paced(peer, slot, start, len, carried) {
            return Some(outcome);
        }
        // One the link does not keep is its session's to answer for.
        let _ = carried;
        // What the frame's room was asked with is no wait of a batch offered later.
        #[cfg(wz_sends_wait)]
        {
            #[cfg(feature = "keeps-rest")]
            let waits = peer.kept_in_place();
            #[cfg(not(feature = "keeps-rest"))]
            let waits = false;
            if !waits {
                peer.let_wait(0);
            }
        }
        let sent = self.send_lent(peer, slot, start, len);
        let tx = self.tx.hold();
        // A link that keeps nothing for its close to write waits for no room past its senders.
        #[cfg(feature = "keeps-rest")]
        let gave_up = peer.close.gave_up();
        #[cfg(not(feature = "keeps-rest"))]
        let gave_up = false;
        if sent == NO_ROOM && !gave_up {
            #[cfg(feature = "keeps-rest")]
            if peer.owes_room() {
                tx.note_for_room(true);
            }
            return None;
        }
        tx.ring_moves().abort(slot);
        Some(match sent {
            // The close gave up: its session counts what a link that ended did not take.
            NO_ROOM => LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
            sent => sent,
        })
    }

    /// Whether a datagram the socket had no room for is kept, by the link or by its session, once the
    /// link wrote what the socket takes now of what it keeps itself.
    #[cfg(wz_datagram_close_waits)]
    fn keeps_refused(&self, peer: &DatagramPeer) -> bool {
        #[cfg(feature = "fragment-pacing")]
        if !self.write_kept_now(peer) {
            return true;
        }
        #[cfg(feature = "keeps-rest")]
        if peer.kept_in_place() && self.tx.keeps_for_room() {
            return true;
        }
        let _ = peer;
        false
    }

    /// The session's Close `close`, the link's last write: written by `send` behind every datagram the
    /// link and its session keep, or kept behind them, and where the socket or the link's ring has no
    /// room for it, for the link's close to write (`Self::close_datagram_turn`), as a stream's Close
    /// waits in its ring.
    #[cfg(wz_datagram_close_waits)]
    pub(crate) fn datagram_last(
        &self,
        close: &[u8],
        send: impl FnOnce() -> LinkSendOutcome,
    ) -> LinkSendOutcome {
        let Some(peer) = self.datagram() else {
            return send();
        };
        let sent = match self.keeps_refused(peer) {
            true => NO_ROOM,
            false => send(),
        };
        let waits = matches!(
            sent,
            NO_ROOM | LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
        );
        if waits && peer.close.keep(close) {
            return LinkSendOutcome::Sent;
        }
        sent
    }

    /// Write the Close the link kept, where it kept one: whether none waits any more.
    #[cfg(wz_datagram_close_waits)]
    fn write_close(&self, peer: &DatagramPeer) -> bool {
        let bytes = peer.close.bytes.get();
        let len = usize::from(peer.close.len.load(Ordering::Relaxed));
        let Some(close @ [_, ..]) = bytes.get(..len) else {
            return true;
        };
        if self.send_datagram(peer, close) == NO_ROOM {
            return false;
        }
        peer.close.len.store(0, Ordering::Release);
        true
    }

    /// One turn of the close of a datagram link, at `now_us` on its closer's clock
    /// (`Self::close_turn`): what the link keeps, then its Close, as far as the socket takes them now.
    /// They wait for the socket's room as a stream's rest does, within the same limit, and what is left
    /// at its end is let go of and told as lost.
    #[cfg(wz_datagram_close_waits)]
    pub(super) fn close_datagram_turn(&self, peer: &DatagramPeer, now_us: u64) -> CloseTurn {
        const LIMIT_US: u64 = if CLOSE_LINGER_US != 0 {
            CLOSE_LINGER_US
        } else {
            wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US
        };
        let due_us = peer.close.due_us.get();
        if close_ended(due_us) || (!self.keeps_refused(peer) && self.write_close(peer)) {
            return CloseTurn::Ended;
        }
        let due_us = if due_us == CLOSE_UNTIMED {
            now_us.saturating_add(LIMIT_US).min(CLOSE_OVER_US)
        } else {
            due_us
        };
        if now_us < due_us {
            peer.close.due_us.set(due_us);
            return CloseTurn::Owes { due_us };
        }
        peer.close.due_us.set(CLOSE_ENDED);
        peer.close.len.store(0, Ordering::Release);
        #[cfg(feature = "fragment-pacing")]
        {
            let left = self.end_kept(peer);
            #[cfg(not(feature = "link-loss-count"))]
            super::tell_close_left(left, super::Unacknowledged::NONE, LIMIT_US);
            #[cfg(feature = "link-loss-count")]
            let _ = left;
        }
        CloseTurn::Ended
    }

    /// The close of a datagram link in one call (`Self::close`): its turns, waiting between them for
    /// the socket's room on a clock of what the stack says the waits took, as a stream's close does.
    #[cfg(wz_datagram_close_waits)]
    pub(super) fn close_datagrams(&self, peer: &DatagramPeer, wait: CloseWait) {
        if close_ended(peer.close.due_us.get()) {
            return;
        }
        // A due another closer began lies on that one's clock.
        peer.close.due_us.set(CLOSE_UNTIMED);
        let bound_us = match wait {
            CloseWait::Room => wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US,
            CloseWait::PeerEnd => CLOSE_OVER_US,
        };
        let mut clock = CloseClock::default();
        let mut stack_us = 0u64;
        loop {
            let now_us = clock.at(stack_us);
            let CloseTurn::Owes { due_us } = self.close_datagram_turn(peer, now_us) else {
                return;
            };
            let left_us = due_us.min(bound_us).saturating_sub(now_us);
            let waited_us = match left_us {
                0 => 0,
                left_us => {
                    let turn_us = self.turn_us(left_us);
                    self.datagram_socket().wait_writable(turn_us).1
                }
            };
            if left_us == 0 || self.close_over(waited_us) {
                let _ = self.close_datagram_turn(peer, CLOSE_OVER_US);
                return;
            }
            stack_us = stack_us.saturating_add(waited_us);
            clock.waited(CloseClock::TICK_US);
        }
    }

    /// The session keeps no batch for the link now (`BoxedLinkDriver::tx_kept_none`), so it owes
    /// its stack nothing for one ([`Self::offer_datagram_frame`]).
    #[cfg(feature = "keeps-rest")]
    pub(crate) fn kept_none(&self) {
        let Some(peer) = self.datagram() else {
            return;
        };
        if self.tx.keeps_for_room() && peer.kept_in_place() {
            self.tx.hold().note_for_room(false);
        }
    }

    /// The link owes its stack no write any more once its socket has room again, where the session
    /// offers the datagram it was refused itself ([`DatagramPeer::owes_room`]): a half another send
    /// holds is that send's, which tells what it finds.
    #[cfg(feature = "keeps-rest")]
    pub(super) fn room_came(&self) {
        if SESSION_KEEPS_REFUSED || !self.tx.keeps_for_room() {
            return;
        }
        let owes = self.datagram().is_some_and(DatagramPeer::owes_room);
        if owes && self.datagram_socket().wait_writable(0).0 {
            if let Some(tx) = self.tx.try_hold() {
                tx.note_for_room(false);
            }
        }
    }

    /// The wait of a datagram link for its next datagram, which the tests of a posted receive ask
    /// of it directly.
    #[cfg(all(
        test,
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "posted-reads"
    ))]
    pub(crate) fn wait_for_next_datagram(&self) {
        self.wait_for_datagram(self.datagram().expect("a datagram link"));
    }

    /// The datagram link, its peer a group (`Opening::of_group`).
    #[cfg(all(test, wz_group_links))]
    pub(crate) fn sending_to_a_group(mut self) -> Self {
        if let FlowKind::Datagram(peer) = &mut self.kind {
            P::Datagrams::held_mut(peer).sends = SendsTo::Group;
        }
        self
    }

    /// The receive timeout the socket of a datagram link is armed with now, which the tests read.
    #[cfg(test)]
    pub(crate) fn armed_wait_ms(&self) -> c_int {
        1 << self.datagram().expect("a datagram link").armed_wait.get()
    }

    /// The ends of a datagram link: none until the peer is known, a dialled link's from its
    /// construction, an accepting one's from the `InitSyn` that binds it. The addresses are lent
    /// as they are; a reader that reports the link writes its locators, so a node that reports
    /// none writes no locator's text.
    pub(super) fn datagram_ends(&self, peer: &DatagramPeer) -> Option<LinkEnds<'_>> {
        let to = peer.binding.peer()?;
        Some(LinkEnds::ip(
            self.datagram_kind(),
            self.local_toward(to),
            to,
        ))
    }

    /// The kind of link a datagram link is: `udp/`, or the kind of the layer its socket's
    /// datagrams cross (`DatagramSocket::LINK`).
    pub(super) fn datagram_kind(&self) -> wz_session_core::link::LinkKind {
        #[cfg(any(feature = "dtls", feature = "raweth"))]
        let kind = self.datagram_socket().datagram_link().kind;
        #[cfg(not(any(feature = "dtls", feature = "raweth")))]
        let kind = LinkProto::Udp.kind();
        kind
    }

    /// The largest batch a datagram link sends. A link whose buffers are declared is bounded by
    /// them: the frame it sends is at most the storage it lends, and the batch it advertises is at
    /// most the datagram it receives whole, as lwIP's session socket declares its slot
    /// (`link_mtu` bounds the session's send budget, so a message past it fragments instead of
    /// being encoded into a slot too short for it).
    ///
    /// Whatever its storage, a frame is one datagram, so it is held to what one carries, UDP's link
    /// MTU as zenoh-pico's is: storage sized to the batch (65,535 bytes at zenoh-pico's host value) would
    /// let a full batch past what the socket sends, and each would be refused and lost.
    pub(super) fn datagram_mtu(&self) -> usize {
        let storage = if self.tx.lends() {
            self.tx.slot_len()
        } else {
            DEFAULT_LINK_MTU
        };
        // A layer over the datagrams takes its own part of each (a `dtls/` record's header and
        // tag), and an Ethernet frame carries more than UDP's: the socket's type states it.
        #[cfg(any(feature = "dtls", feature = "raweth"))]
        let mtu = self.datagram_socket().datagram_link().mtu;
        #[cfg(not(any(feature = "dtls", feature = "raweth")))]
        let mtu = wz_session_core::link::UDP_LINK_MTU;
        storage.min(mtu)
    }

    /// Have `waker` woken as another reader of a socket the link shares with its port takes a
    /// datagram for this link off it (`DatagramSocket::wake_on_input`); a stream's bytes are its
    /// link's alone to read.
    #[cfg(all(feature = "udp-listen", not(feature = "session-slot")))]
    pub(crate) fn wake_on_input(&self, waker: &core::task::Waker) {
        if self.datagram().is_some() {
            self.datagram_socket().wake_on_input(waker);
        }
    }

    /// The room a datagram link has for a frame. The socket takes a datagram whole and at once, so
    /// the link's ring holds only the frames the session holds lent, which the session's own sends
    /// settle: it always has room, and never waits under the session's lock. A link that paces its
    /// fragments keeps a fragment not due yet in the record it was lent: its sender waits only
    /// while those fill the ring, and on one that keeps what its socket had no room for while it
    /// keeps any. A link that keeps none of those is told here what its sender may wait, and waits in
    /// the send the socket refuses alone ([`Self::sent_with_room`]): asking the socket
    /// first would cost every datagram a call of the stack's. One whose socket refused a datagram
    /// and has no room since says so to a sender that may not wait, whose message then takes no
    /// number.
    pub(super) fn datagram_room(&self, peer: &DatagramPeer, wait: RoomWait) -> RoomAnswer {
        #[cfg(feature = "fragment-pacing")]
        if let Some(answer) = self.wait_paced(peer, wait) {
            #[cfg(wz_sends_wait)]
            peer.let_wait(most_us(wait).saturating_sub(answer.waited_us));
            return answer;
        }
        // A group's link over a program's transport, whose socket holds the sender of a message
        // that may wait, asked here whether it may; a unicast link over one keeps what the
        // program refuses, above.
        #[cfg(feature = "app-link")]
        if self.datagram_socket().room_is_asked() {
            let (room, waited_us) = self.datagram_socket().wait_writable(most_us(wait));
            return RoomAnswer {
                room: if room {
                    LinkRoom::Free
                } else {
                    LinkRoom::Congested
                },
                waited_us,
            };
        }
        #[cfg(feature = "keeps-rest")]
        if most_us(wait) == 0
            && self.tx.keeps_for_room()
            && !self.datagram_socket().wait_writable(0).0
        {
            return RoomAnswer::at_once(LinkRoom::Congested);
        }
        #[cfg(wz_sends_wait)]
        peer.let_wait(most_us(wait));
        #[cfg(not(wz_sends_wait))]
        let _ = (peer, wait);
        RoomAnswer::at_once(LinkRoom::Free)
    }

    /// The promise of room for `frames` frames a datagram link gives
    /// (`Self::try_reserve_rooms_for`), asked with no wait. A link that keeps what it does not send
    /// at once promises the records of its ring and holds them, as a stream's does. Any other
    /// promises that its socket takes a datagram now, for however many frames, with a permit that
    /// holds nothing: the room is the socket's, which another sender may take before the send, and
    /// the sender then offers what the socket refused of it again until it takes it.
    #[cfg(wz_room_promises)]
    pub(super) fn promise_datagrams(
        &self,
        peer: &DatagramPeer,
        priority: Priority,
        frames: usize,
    ) -> Option<RoomPermit> {
        #[cfg(feature = "fragment-pacing")]
        if let Some(answer) = self.wait_paced(peer, RoomWait::Drop { wait_us: 0 }) {
            return match answer.room {
                LinkRoom::Free => {
                    let frames = frames.max(1);
                    let tx = self.tx.hold();
                    let past = tx.promised().saturating_add(frames);
                    tx.region()
                        .has_room_for_frames(past, TxLane::of(priority))
                        .then(|| tx.promise(frames))
                }
                // As a stream that ended: the send that follows reports the end.
                LinkRoom::Gone => Some(RoomPermit::trivial()),
                LinkRoom::Congested => None,
            };
        }
        let _ = (peer, priority, frames);
        let (room, _) = self.datagram_socket().wait_writable(0);
        room.then(RoomPermit::trivial)
    }

    /// [`Self::lend_datagram`] of a frame with no promise of room: none where the frames the link
    /// promised take the rest of its ring.
    pub(super) fn lend_datagram_unpromised(
        &self,
        want: usize,
        priority: Priority,
    ) -> Option<TxLent> {
        #[cfg(all(wz_room_promises, feature = "fragment-pacing"))]
        if self.promises_room() && !self.has_room_past_promises() {
            return None;
        }
        self.lend_datagram(want, priority)
    }

    // The room is the reservation itself: where the session's own lends fill the ring there is none
    // until the session settles them. A link whose session accepts nothing and that paces nothing
    // shares no pool of slots another link could hold, and the session's lock of the conduit keeps
    // its own from being taken in between: the room alone.
    // Out of line: a stream's send, which asks its link by the same entry, holds none of it.
    #[inline(never)]
    pub(super) fn datagram_room_lent(
        &self,
        peer: &DatagramPeer,
        priority: Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        let answer = self.datagram_room(peer, wait);
        if answer.room != LinkRoom::Free {
            return (answer, None);
        }
        #[cfg(any(feature = "session-unicast-accept", feature = "fragment-pacing"))]
        {
            let lent = self.lend_datagram_unpromised(usize::MAX, priority);
            let room = if lent.is_some() {
                LinkRoom::Free
            } else {
                LinkRoom::Congested
            };
            (RoomAnswer { room, ..answer }, lent)
        }
        #[cfg(not(any(feature = "session-unicast-accept", feature = "fragment-pacing")))]
        {
            let _ = priority;
            (answer, None)
        }
    }
}
