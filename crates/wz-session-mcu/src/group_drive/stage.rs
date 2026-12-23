// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's transmit state as a host that steps its group itself holds it: the state
//! (`super::GroupTxCore`), which the host places where it keeps the group's row beside the group's
//! transport (`GroupLinkCell`), and sends through from its producers, its reply sinks and its
//! step. No allocation is made for a join.
//!
//! A message of the session is sent through the group's send place on the thread that sends it, as
//! zenoh-pico's put writes a multicast message on its caller's thread
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`):
//! the place entered, the frame numbered and written into its batch, and the batch offered to the
//! socket through the driver (`super::GroupDriver`), which waits on it, or keeps it, as the
//! session's `multicast-send-hold` says. Nothing is queued between the place and the socket, so
//! the group's JOIN advertises the numbers the place handed out, less the frame it keeps.

use core::cell::{Cell, RefCell};
use core::net::SocketAddr;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};

use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::SessionRuntime;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::multicast_reply_sink::{Enqueued, MulticastReplyEnqueue};
use wz_session_core::owned_send::{with_send, OwnedSend};
use wz_session_core::send_place::{conduit_of, PlaceMessage, PlaceRide, PlaceWire};
use wz_session_core::transport_tx::OutboundMessage;
use wz_session_core::tx_deadline::{PushDeadline, PushOutcome};

use super::driver::{try_batch, GroupBatch};
use super::tx_state::open_outside_window;
use super::{GroupDriver, GroupPort, GroupTxCore, GroupTxPace, ReplyOffer};

impl<R: SessionRuntime, D: PlaceWire> GroupTxCore<R, D> {
    /// Send `message`, a message of the session lent for the call (its body written by its
    /// encoder where the frame is built), within the message's own wait for room: pushed, it is
    /// counted as one network message of its count's class; congested, or dropped at once behind
    /// another sender of its conduit, it is a drop of its conduit; refused by its codec, it is
    /// answered so. A send on a group whose link the session no longer holds is lost with the link
    /// and answered pushed, as a multicast transport closes nothing on one. The state's first
    /// message leaves behind its JOIN, sent at once ahead of it; one whose JOIN cannot leave now
    /// is a drop of its conduit, answered congested.
    pub fn push_encoded(&self, message: &OutboundMessage<'_>) -> PushOutcome {
        self.push_riding(message, false).0
    }

    /// [`Self::push_encoded`], the message riding, where `coalesce` in a build that carries
    /// `group-tx-coalesce`, a frame left open for the messages sent after it, as a batch window
    /// holds one (the `group-tx-coalesce` policy on): the frame leaves once it is full, at an
    /// express message, ahead of what the state sends unframed, and at the holder's next step
    /// ([`Self::offer_held`]). Answered with whether the place keeps a frame open outside a batch
    /// window, which that step owes the socket.
    pub fn push_riding(
        &self,
        message: &OutboundMessage<'_>,
        coalesce: bool,
    ) -> (PushOutcome, bool) {
        let conduit = conduit_of(self.params.is_qos, message.outbound.conduit.priority);
        if !self.lead() {
            self.count_drop(conduit);
            return (PushOutcome::Congested, false);
        }
        // Another sender inside the place is the dropping send's held lock; a refusal past the
        // codec, which a group with no reassembly bound does not meet, is lost with the message.
        let (outcome, open) = self
            .with_place(|place, wire| {
                let placed = PlaceMessage::of(&message.outbound, &self.params.tx_queue);
                let ride = PlaceRide {
                    in_window: place.windowed()
                        || (coalesce && cfg!(feature = "group-tx-coalesce")),
                    reserved: false,
                };
                let mut deadline = PushDeadline::new(placed.droppable, &self.params.tx_queue);
                let pushed = place.push_riding(wire, placed, message.body, ride, &mut deadline);
                (pushed, open_outside_window(place))
            })
            .unwrap_or((Ok(PushOutcome::Held), false));
        let outcome = outcome.unwrap_or(PushOutcome::Pushed);
        match outcome {
            PushOutcome::Pushed | PushOutcome::Lost => self.count_sent(conduit, &message.count),
            // A group closes nothing on a blocking message's expiry: its cut chain is a drop.
            PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held => {
                self.count_drop(conduit)
            }
            PushOutcome::Refused(_) => {}
        }
        (outcome, open)
    }
}

/// The first, fallible half of a group's join ([`ReadyDriver::over`]): the driver that sends on
/// the group's transport, the bytes its batch is written into, whether a datagram the socket
/// refuses is kept, and the most bytes the transport's datagram carries.
pub struct ReadyDriver<T, P> {
    driver: GroupDriver<T, P>,
    bytes: GroupBatch,
    holds: bool,
    datagram: u16,
}

impl<T: GroupTransport + 'static, P: GroupTxPace + 'static> ReadyDriver<T, P> {
    /// The driver made over `link` (the transport the holder placed, which the group's session
    /// opens), sending on the link and waiting on the socket's room with what `pace` makes of the
    /// link's sender, and the group's batch: of the transport's datagram where it carries less
    /// than the group's batch (a raw Ethernet frame). A datagram the socket refuses is kept for the
    /// next write where `holds` (the session's `multicast-send-hold` policy), and waited on
    /// otherwise, as zenoh-pico's group send does. `None` when the heap has no room for the
    /// batch. The state itself is made by the infallible half ([`ReadyDriver::placed`]), so a
    /// holder that keeps one state in place lets the state before go only once the join can no
    /// longer be refused, and writes the new one where it lies.
    pub fn over(
        link: GroupLink<T>,
        params: &MulticastParams,
        holds: bool,
        pace: impl FnOnce(GroupSender<T>) -> P,
    ) -> Option<Self> {
        let datagram = link.frame_budget();
        let bytes = try_batch(usize::from(params.batch_on(datagram)))?;
        let driver = GroupDriver::over(link.sender(), pace(link.sender()));
        Some(Self {
            driver,
            bytes,
            holds,
            datagram,
        })
    }

    /// The driver paces the group's fragments with `pacer` (`GroupLinkDriver::pace_fragments`), as
    /// the session's `datagram-fragment-pacing` policy says.
    #[cfg(feature = "fragment-pacing")]
    pub fn paced(self, pacer: wz_session_core::fragment_pacing::FragmentPacer) -> Self {
        self.driver.pace_fragments(pacer);
        self
    }

    /// The second, infallible half of a group's join: the transmit state of the group `params`
    /// describes over the driver, its frames cut to the batch, its replies held to the
    /// `MAX_MULTICAST_REPLIES` of `limits`, and its JOIN stating `params`.
    #[inline]
    pub fn placed<R: SessionRuntime>(
        self,
        params: &MulticastParams,
        limits: &SessionLimits,
    ) -> GroupTxCore<R, GroupDriver<T, P>> {
        let Self {
            driver,
            bytes,
            holds,
            datagram,
        } = self;
        GroupTxCore::new(driver, bytes, holds, params, datagram, limits)
    }
}

// A group's replies are sent through its transmit state at once (`GroupTxCore::admit_reply`).
impl<R: SessionRuntime, D: PlaceWire> MulticastReplyEnqueue for GroupTxCore<R, D> {
    // Framed as a link frames its owned sends (`owned_send::with_send`).
    fn enqueue(&self, send: OwnedSend) {
        let _ = with_send(&send, self.declare_form(), |message| {
            self.admit_reply(&message)
        });
    }

    // Written from where the reply lies into the frame by the writer of its kind, as a link's
    // writer writes it: no owned record of it is built, and no copy of it is made on the heap. A
    // reply refused for want of room is counted as dropped; one its writer refuses is the sink's
    // to answer.
    #[inline(always)]
    fn enqueue_reply(
        &self,
        reply: wz_session_core::multicast_reply_sink::MulticastReply<'_>,
    ) -> Enqueued {
        match reply.encoded(|message| self.offer_reply(message)) {
            Some(ReplyOffer::Taken | ReplyOffer::Denied) => Enqueued::Taken,
            Some(ReplyOffer::Refused) => {
                self.counts().count_reply_drop();
                Enqueued::Taken
            }
            Some(ReplyOffer::Unwritten) | None => Enqueued::Unwritable,
        }
    }

    fn count_unwritable_reply(&self) {
        self.counts().count_unwritable_reply();
    }
}

/// A group's transport, shared by the group's session task and its face: the task opens it as the
/// session's link, beacons on it and lets it go, and the group's driver sends on it what the
/// group's transmit state hands over, on the thread that sends, as zenoh-pico's put writes a
/// multicast message on its caller's thread
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).
/// The holder places it where it keeps the group's row, no allocation of its own, and lets it go
/// as the group is left, after the transmit state whose driver sends on it ([`GroupLink::at`]).
pub struct GroupLinkCell<T> {
    transport: RefCell<T>,
    open: Cell<bool>,
    /// Whether the session that held the transport ended ([`GroupLink::end`]), or a send of the
    /// half that sends found the link lost: written by the session's reader as the session ends,
    /// with no hold of that half, or by the holder whose send the carrier did not outlast, and read
    /// by whoever holds that half, which carries nothing from then, though it is let go of only by
    /// its holder. One word of loads and stores alone, which every target the shell runs on has.
    ended: AtomicBool,
}

impl<T: GroupTransport> GroupLinkCell<T> {
    /// `transport`, to be shared: not open until the session's task opens it.
    pub fn new(transport: T) -> Self {
        Self {
            transport: RefCell::new(transport),
            open: Cell::new(false),
            ended: AtomicBool::new(false),
        }
    }
}

impl<T> GroupLinkCell<T> {
    /// Whether the transport carries what is sent on it: opened by its session, which has not
    /// ended, and not found lost by a send.
    fn carries(&self) -> bool {
        self.open.get() && !self.ended.load(Ordering::Acquire)
    }

    /// Nothing sent on the transport is carried from here on.
    fn end(&self) {
        self.ended.store(true, Ordering::Release);
    }
}

/// A handle on the [`GroupLinkCell`] a holder placed: what the group's session task opens, reads
/// and beacons on, and what the face closes. Copied, it is the same transport.
pub struct GroupLink<T>(NonNull<GroupLinkCell<T>>);

impl<T> Clone for GroupLink<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for GroupLink<T> {}

impl<T> GroupLink<T> {
    /// The handle of a transport that lives as long as the program.
    pub fn of(cell: &'static GroupLinkCell<T>) -> Self {
        Self(NonNull::from(cell))
    }

    /// The handle of the transport at `cell`, which the holder placed where it keeps the group's
    /// row.
    ///
    /// # Safety
    ///
    /// The cell lies whole at `cell` and does not move for as long as this handle, a copy of it, a
    /// sender made from it ([`Self::sender`]) or a driver that holds such a sender is reachable:
    /// the holder lets the group's transmit state, which holds its driver, go before it lets the
    /// cell go. Every other reference to the cell is a shared one.
    pub unsafe fn at(cell: NonNull<GroupLinkCell<T>>) -> Self {
        Self(cell)
    }

    fn cell(&self) -> &GroupLinkCell<T> {
        // SAFETY: the cell lies whole at the pointer while the handle is reachable (`Self::at`),
        // reached through shared references alone.
        unsafe { self.0.as_ref() }
    }

    /// Whether the session holds the transport open ([`GroupSender::is_open`]).
    pub fn is_open(&self) -> bool {
        self.cell().carries()
    }

    /// The session that held the transport ended: from here on nothing sent on it is carried, and
    /// [`Self::is_open`] answers so, though the half that sends is let go of (`close`) only by
    /// its holder. What the session's reader marks as the session ends, with no hold of that half.
    pub fn end(&self) {
        self.cell().end();
    }

    /// Whether the link was lost: its session ended, at its open or after it, or a send found its
    /// carrier down. Nothing sent on it leaves from then, let go of or not. One whose session is
    /// not opened yet has lost nothing.
    pub fn lost(&self) -> bool {
        self.cell().ended.load(Ordering::Acquire)
    }

    /// The side of the transport the group's driver sends through.
    pub fn sender(&self) -> GroupSender<T> {
        GroupSender(self.0)
    }
}

/// The side of a [`GroupLink`] a group's driver sends through: what the transmit state's walk
/// hands over leaves on the transport while the session holds it open.
pub struct GroupSender<T>(NonNull<GroupLinkCell<T>>);

impl<T> Clone for GroupSender<T> {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl<T> GroupSender<T> {
    fn cell(&self) -> &GroupLinkCell<T> {
        // SAFETY: a sender is made of a handle (`GroupLink::sender`), whose cell outlives every
        // driver that holds the sender (`GroupLink::at`).
        unsafe { self.0.as_ref() }
    }
}

// The sender is the port of the state's driver: what the walk hands it leaves on the socket the
// face shares, from whichever task sends.
impl<T: GroupTransport> GroupPort for GroupSender<T> {
    fn send_now(&self, datagram: &[u8]) -> Option<GroupSend> {
        let cell = self.cell();
        if !cell.carries() {
            return None;
        }
        let mut transport = cell.transport.try_borrow_mut().ok()?;
        let sent = transport.try_send_to_group(datagram);
        // A send that lost the link answers for it at once, ahead of the session's step that reads
        // the carrier: its caller is told by this very send.
        if sent == GroupSend::Lost {
            cell.end();
        }
        Some(sent)
    }
}

impl<T: GroupTransport> GroupSender<T> {
    /// Whether the session holds the transport open: a group whose session let it go, or ended, is
    /// written by nothing, so nothing waits for its socket.
    pub fn is_open(&self) -> bool {
        self.cell().carries()
    }

    /// Hold the sender `timeout_us` in the transport's hold (`GroupTransport::hold_for`): whether
    /// it held, and how long it took. Nothing is held while another holder has the transport in
    /// hand, nor once the session let it go.
    #[cfg(feature = "fragment-pacing")]
    pub fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        let cell = self.cell();
        if !cell.carries() {
            return (false, 0);
        }
        cell.transport
            .try_borrow()
            .map_or((false, 0), |transport| transport.hold_for(timeout_us))
    }
}

impl<T: GroupTransport> GroupTransport for GroupLink<T> {
    fn open(&mut self) -> bool {
        let opened = self.cell().transport.borrow_mut().open();
        self.cell().open.set(opened);
        opened
    }

    // Out of line: each holder that lets a group's link go inlined the transport's close.
    #[inline(never)]
    fn close(&mut self) {
        self.cell().open.set(false);
        self.cell().transport.borrow_mut().close();
    }

    fn service(&self) {
        self.cell().transport.borrow().service();
    }

    fn carrier_up(&self) -> bool {
        self.cell().transport.borrow().carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        self.cell().transport.borrow_mut().send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        self.cell()
            .transport
            .borrow_mut()
            .try_send_to_group(datagram)
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        self.cell().transport.borrow().wait_for_room(timeout_us)
    }

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.cell().transport.borrow().hold_for(timeout_us)
    }

    fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
        self.cell().transport.borrow().room_wait()
    }

    fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
        self.cell().transport.borrow().input_wait()
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.cell().transport.borrow_mut().recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.cell().transport.borrow().keeps_input()
    }

    fn keep(&mut self) {
        self.cell().transport.borrow_mut().keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.cell().transport.borrow().lends_until_next_receive()
    }

    fn frame_budget(&self) -> u16 {
        self.cell().transport.borrow().frame_budget()
    }

    fn group_addr(&self) -> Option<SocketAddr> {
        self.cell().transport.borrow().group_addr()
    }

    fn source_addr(&self) -> Option<SocketAddr> {
        self.cell().transport.borrow().source_addr()
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.cell().transport.borrow().interfaces_of(address, each)
    }
}

#[cfg(test)]
mod tests {
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::{GroupSend, GroupTransport, UDP_GROUP_DATAGRAM};
    use wz_runtime_coop::{ClockSource, CoopRuntime};
    use wz_session_core::join_decode::decode_join;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::multicast_params::MulticastParams;
    use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;
    use wz_session_core::multicast_tx::multicast_put_literal;
    use wz_session_core::owned_send::OwnedSend;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::qos::Priority;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::sn::{self, MulticastTxConduits};
    use wz_session_core::tx_deadline::PushOutcome;
    use wz_session_core::wire_const::T_MID_JOIN;
    use wz_session_core::WhatAmI;

    use wz_session_core::send_place::PlaceWire;

    use super::{
        GroupDriver, GroupLink, GroupLinkCell, GroupSender, GroupTxCore, GroupTxPace, ReadyDriver,
    };

    /// A clock that never moves: the beacon, due at every step, is what moves the pump.
    #[derive(Clone, Default)]
    struct Frozen;

    impl ClockSource for Frozen {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// The runtime the stage's transmit state is made in.
    type Rt = CoopRuntime<Frozen>;

    /// The payloads the tests put on the group, by which a datagram is told apart.
    const PAYLOADS: [&str; 3] = ["first", "second", "third"];

    /// What the group's socket took, in order, how many more it takes before it is full, how many
    /// of the stack's group tables its transports hold, and the most a datagram of it carries
    /// where that is not a UDP datagram's.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
        room: usize,
        tables: usize,
        budget: Option<u16>,
        /// How many of the drivers' paces were let go of, each with its driver.
        paces_gone: usize,
        /// Whether the stack fails every send.
        fail: bool,
        /// How many sends the stack failed.
        failed: usize,
        /// Whether the stack reports the group's carrier down.
        down: bool,
        /// The host's clock, in microseconds.
        now_us: u64,
        /// Whether the host holds a sender for a time it is asked, and the holds it made.
        #[cfg(feature = "fragment-pacing")]
        can_hold: bool,
        #[cfg(feature = "fragment-pacing")]
        held: Vec<u64>,
    }

    /// A transport of the stack: it holds one of the stack's group tables until it is dropped.
    struct Socket(Rc<RefCell<Wire>>);

    impl Socket {
        /// A transport joined on `wire`, or none while the stack's one table is held.
        fn join(wire: &Rc<RefCell<Wire>>) -> Option<Self> {
            if wire.borrow().tables > 0 {
                return None;
            }
            wire.borrow_mut().tables += 1;
            Some(Self(Rc::clone(wire)))
        }
    }

    impl Drop for Socket {
        fn drop(&mut self) {
            self.0.borrow_mut().tables -= 1;
        }
    }

    impl GroupTransport for Socket {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            !self.0.borrow().down
        }

        // The beacon leaves this way, whatever room there is: what it advertises is what is read.
        fn send_to_group(&mut self, datagram: &[u8]) {
            self.0.borrow_mut().seen.push(datagram.to_vec());
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            let mut wire = self.0.borrow_mut();
            if wire.fail {
                wire.failed += 1;
                return if wire.down {
                    GroupSend::Lost
                } else {
                    GroupSend::Failed
                };
            }
            if wire.room == 0 {
                return GroupSend::Full;
            }
            wire.room -= 1;
            wire.seen.push(datagram.to_vec());
            GroupSend::Sent
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn frame_budget(&self) -> u16 {
            self.0.borrow().budget.unwrap_or(UDP_GROUP_DATAGRAM)
        }
    }

    /// A transport that reaches its group at the address it holds, where it holds one, and does
    /// nothing else.
    struct Addressed(Option<SocketAddr>);

    impl GroupTransport for Addressed {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, _datagram: &[u8]) {}

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }

        fn group_addr(&self) -> Option<SocketAddr> {
            self.0
        }
    }

    /// A group's address is its transport's own answer through the handle its session and its
    /// face share, and none through it from a transport that states none. Turned red by a handle
    /// that leaves the call to the provided answer (`GroupLink`).
    #[test]
    fn a_groups_address_is_its_transports_through_the_shared_handle() {
        let at = SocketAddr::from(([224, 0, 0, 1], 40_000));
        for stated in [Some(at), None] {
            let cell = GroupLinkCell::new(Addressed(stated));
            // SAFETY: the cell lies on this frame, which outlives the handle, and is reached
            // through shared references alone.
            let link = unsafe { GroupLink::at(core::ptr::NonNull::from(&cell)) };
            assert_eq!(link.group_addr(), stated);
        }
    }

    /// The host the driver waits with: a wait frees one datagram's room, as a socket that drains
    /// does; the group ends with its link.
    struct Host {
        wire: Rc<RefCell<Wire>>,
        link: GroupSender<Socket>,
    }

    impl GroupTxPace for Host {
        fn pass(&self) {}

        fn now_us(&self) -> u64 {
            self.wire.borrow().now_us
        }

        fn wait_writable(&self, _wait_us: u64) -> bool {
            self.wire.borrow_mut().room += 1;
            true
        }

        // A hold takes on the host's clock what it is asked, where the host can hold.
        #[cfg(feature = "fragment-pacing")]
        fn hold_for(&self, wait_us: u64) -> (bool, u64) {
            let mut wire = self.wire.borrow_mut();
            if !wire.can_hold {
                return (false, 0);
            }
            wire.held.push(wait_us);
            wire.now_us += wait_us;
            (true, wait_us)
        }

        fn ended(&self) -> bool {
            !self.link.is_open()
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            self.wire.borrow_mut().paces_gone += 1;
        }
    }

    /// A group whose beacon is due at every step.
    fn params() -> MulticastParams {
        MulticastParams {
            whatami: WhatAmI::Peer,
            zid: wz_session_core::session_zid::SessionZid::from_array([0xAA, 0xBB, 0xCC, 0xDD]),
            lease_ms: 5_000,
            join_interval_ms: 0,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf::of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD),
            link_rx: LinkRxConf::default(),
            max_sessions: None,
            policy: SessionPolicy::defaults(),
            limits: SessionLimits::BUILD,
        }
    }

    /// A socket with `room` datagrams of room.
    fn wire(room: usize) -> Rc<RefCell<Wire>> {
        Rc::new(RefCell::new(Wire {
            room,
            ..Wire::default()
        }))
    }

    /// A group as its holder keeps it in the group's row: the transmit state, then the transport it
    /// was joined over, let go of in that order, so the driver that sends on the transport goes
    /// before the transport does.
    struct Joined<D> {
        core: GroupTxCore<Rt, D>,
        cell: Placed,
    }

    impl<D> Joined<D> {
        /// The handle on the transport the face and the session hold.
        fn link(&self) -> GroupLink<Socket> {
            // SAFETY: the cell does not move, and the transmit state that holds its sender is let
            // go of first (the fields' order).
            unsafe { GroupLink::at(self.cell.at()) }
        }
    }

    /// A transport's cell on the heap, held by the pointer its handles are made from: a box would
    /// claim the cell whole each time it moved, and the handles reach it all the while.
    struct Placed(core::ptr::NonNull<GroupLinkCell<Socket>>);

    impl Placed {
        fn new(socket: Socket) -> Self {
            Self(core::ptr::NonNull::from(alloc::boxed::Box::leak(
                alloc::boxed::Box::new(GroupLinkCell::new(socket)),
            )))
        }

        fn at(&self) -> core::ptr::NonNull<GroupLinkCell<Socket>> {
            self.0
        }
    }

    impl Drop for Placed {
        fn drop(&mut self) {
            // SAFETY: the cell was boxed by `Placed::new` and is let go of once, here.
            drop(unsafe { alloc::boxed::Box::from_raw(self.0.as_ptr()) });
        }
    }

    /// The group joined on `wire` as a holder joins it: its transport placed and opened, and the
    /// transmit state over a driver that sends on it, keeping what a full socket refuses where the
    /// build keeps it.
    fn joined(
        wire: &Rc<RefCell<Wire>>,
        limits: &SessionLimits,
    ) -> Joined<GroupDriver<Socket, Host>> {
        let socket = Socket::join(wire).expect("the stack's table is free");
        let cell = Placed::new(socket);
        // SAFETY: as for `Joined::link`: the cell does not move and outlives the transmit state.
        let mut link = unsafe { GroupLink::at(cell.at()) };
        let core = ReadyDriver::over(link, &params(), true, |link| Host {
            wire: Rc::clone(wire),
            link,
        })
        .expect("the heap takes the batch")
        .placed(&params(), limits);
        assert!(link.open());
        Joined { core, cell }
    }

    /// [`joined`], its driver pacing the group's fragments one at a time, 1 000 us apart.
    #[cfg(feature = "fragment-pacing")]
    fn joined_paced(wire: &Rc<RefCell<Wire>>) -> Joined<GroupDriver<Socket, Host>> {
        let socket = Socket::join(wire).expect("the stack's table is free");
        let cell = Placed::new(socket);
        // SAFETY: as for `Joined::link`: the cell does not move and outlives the transmit state.
        let mut link = unsafe { GroupLink::at(cell.at()) };
        let core = ReadyDriver::over(link, &params(), true, |link| Host {
            wire: Rc::clone(wire),
            link,
        })
        .expect("the heap takes the batch")
        .paced(wz_session_core::fragment_pacing::FragmentPacer::new(
            1, 1_000,
        ))
        .placed(&params(), &SessionLimits::defaults());
        assert!(link.open());
        Joined { core, cell }
    }

    /// How many datagrams of a put the socket took: those that are not the group's JOIN.
    #[cfg(feature = "fragment-pacing")]
    fn fragments_taken(wire: &RefCell<Wire>) -> usize {
        taken(wire).iter().filter(|&&what| what != "join").count()
    }

    fn put(payload: &str) -> OwnedSend {
        multicast_put_literal("demo/stage", payload.as_bytes()).expect("a put")
    }

    /// Send a put of `payload` on the group's test key, written from its parts, as the group's
    /// publish sends one.
    fn push_put<D: PlaceWire>(stage: &GroupTxCore<Rt, D>, payload: &str) -> PushOutcome {
        wz_session_core::multicast_tx::multicast_tx_publication(
            wz_session_core::declare_form::GroupKey::literal("demo/stage"),
            wz_session_core::sample::SampleKind::Put,
            payload.as_bytes(),
            &wz_session_core::metadata::PushMetadata::default(),
            true,
            Priority::DEFAULT,
            |message| stage.push_encoded(message),
        )
    }

    /// What the socket took, each as `join` or the payload of the put it carried.
    fn taken(wire: &RefCell<Wire>) -> Vec<&'static str> {
        wire.borrow()
            .seen
            .iter()
            .map(|datagram| {
                if datagram.first().is_some_and(|h| h & 0x1f == T_MID_JOIN) {
                    return "join";
                }
                PAYLOADS
                    .into_iter()
                    .find(|payload| datagram.ends_with(payload.as_bytes()))
                    .unwrap_or("other")
            })
            .collect()
    }

    /// The next reliable number the JOIN encoded from what `stage` advertises reads.
    fn advertised<D: PlaceWire>(stage: &GroupTxCore<Rt, D>) -> u64 {
        let params = params();
        let mut on = MulticastTxConduits::new(sn::mask_from_res(params.seq_num_res));
        stage.advertised(&mut on);
        let mut beacon = [0u8; JOIN_MAX_BYTES];
        let Ok(len) = encode_join_into_slice(&params, &on, &mut beacon) else {
            panic!("a JOIN of the group's numbers");
        };
        decode_join(&beacon[..len])
            .expect("the JOIN reads back")
            .next_sn_reliable
    }

    /// A message of the session leaves on the socket as it is sent, with nothing queued between
    /// but the stage's first JOIN, and the group's JOIN advertises the number past the last one
    /// handed over. Turned red by a send that does not reach the socket in the call, or a JOIN
    /// that reads the numbers of anything but the walk.
    #[test]
    fn a_message_leaves_as_it_is_sent_and_the_join_reads_past_it() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(advertised(stage), 0);
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(push_put(stage, "second"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first", "second"]);
        assert_eq!(advertised(stage), 2);
        assert_eq!(stage.drops_total(), 0);
    }

    /// A put its writer refuses (a key past the protocol's `u16` length) is answered so, with
    /// nothing sent, no number taken and no drop counted, and the put after it leaves as the first.
    /// The CONTROL is that put. Turned red by a push that answers a refused message as sent
    /// (`GroupTxCore::push_riding`), or one that takes a number for it.
    #[test]
    fn a_put_past_its_keys_bound_is_refused_with_nothing_sent() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        let past = "k".repeat(usize::from(u16::MAX) + 1);
        let refused = wz_session_core::multicast_tx::multicast_tx_publication(
            wz_session_core::declare_form::GroupKey::literal(&past),
            wz_session_core::sample::SampleKind::Put,
            b"refused",
            &wz_session_core::metadata::PushMetadata::default(),
            true,
            Priority::DEFAULT,
            |message| stage.push_encoded(message),
        );
        assert!(matches!(refused, PushOutcome::Refused(_)), "{refused:?}");
        assert_eq!(taken(&wire), ["join"], "nothing of it left");
        assert_eq!(advertised(stage), 0, "no number taken");
        assert_eq!(stage.drops_total(), 0);
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed, "CONTROL");
        assert_eq!(taken(&wire), ["join", "first"]);
    }

    /// A JOIN sent ahead of what follows leaves at once, before a message sent through the state
    /// after it, and advertises the number that message takes, so a member that admits the group
    /// from the JOIN takes the message. Turned red by a JOIN that does not leave in the call
    /// (`GroupTxCore::join_at_once`), or one that advertises another number.
    #[test]
    fn a_join_ahead_leaves_before_what_follows_and_advertises_its_number() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert!(stage.join_at_once(), "the JOIN left in the call");
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"]);
        let joins: Vec<u64> = wire
            .borrow()
            .seen
            .iter()
            .filter_map(|datagram| decode_join(datagram).map(|join| join.next_sn_reliable))
            .collect();
        assert_eq!(joins, [0], "the number the message behind it took");
        assert_eq!(advertised(stage), 1, "CONTROL: the message took 0");
    }

    /// A step's own sends leave through the stage in their order: the JOIN, then the tick's end,
    /// which reads the JOIN as speech in the tick and sends no KeepAlive, and a quiet tick's end
    /// sends one; a step that owes neither sends nothing. The CONTROL is the quiet tick's
    /// KeepAlive. Turned red by a tick ended before the JOIN (`GroupTxCore::own_sends`), which
    /// sends a KeepAlive ahead of it.
    #[test]
    fn a_steps_own_sends_leave_the_join_first_and_a_quiet_tick_alone_keeps_alive() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        stage.own_sends(true, true);
        assert_eq!(
            taken(&wire),
            ["join"],
            "the JOIN spoke in the tick it ended"
        );
        stage.own_sends(false, true);
        assert_eq!(
            taken(&wire),
            ["join", "other"],
            "CONTROL: a quiet tick ends with a KeepAlive"
        );
        assert_eq!(
            wire.borrow().seen.last().map(Vec::as_slice),
            Some(&[wz_session_core::wire_const::T_MID_KEEP_ALIVE][..])
        );
        stage.own_sends(false, false);
        assert_eq!(taken(&wire).len(), 2, "nothing owed, nothing sent");
    }

    /// A JOIN the full socket has no room for, or that a link the session no longer holds open
    /// cannot carry, does not leave, and the call answers so, for its holder to owe it the
    /// session's next step; nothing leaves, and the state is not announced. The CONTROL is the same
    /// state once the socket has room, whose JOIN leaves at once. Turned red by a JOIN answered
    /// sent where it did not leave, or one that leaves on a closed link.
    #[test]
    fn a_join_at_once_that_cannot_leave_now_answers_so() {
        let wire = wire(0);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        let mut link = stage_placed.link();
        assert!(!stage.join_at_once(), "the full socket took no JOIN");
        assert!(
            wire.borrow().seen.is_empty(),
            "the full socket took nothing"
        );
        assert!(!stage.announced());

        wire.borrow_mut().room = 1;
        assert!(stage.join_at_once(), "CONTROL: a socket with room takes it");
        assert_eq!(taken(&wire), ["join"]);

        wire.borrow_mut().room = 1;
        link.close();
        assert!(!stage.join_at_once(), "a closed link carries no JOIN");
        assert_eq!(taken(&wire), ["join"], "a closed link carries nothing");
    }

    /// Nothing the stage sends leaves ahead of its first JOIN, which a member must have heard to
    /// take any frame of the group: a message or a reply sent first takes the JOIN out at once
    /// ahead of it, and one whose JOIN cannot leave now, on a full socket or a link not held open,
    /// leaves neither and is a drop, counted. The CONTROL is the same stage once the socket has
    /// room. Turned red by a stage that lets a frame out before its JOIN (`GroupTxCore::lead`), or one
    /// that sends a JOIN ahead of every frame.
    #[test]
    fn nothing_leaves_a_stage_ahead_of_its_first_join() {
        let shut = wire(8);
        let wire = wire(0);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Congested);
        stage.enqueue(put("second"));
        assert!(
            wire.borrow().seen.is_empty(),
            "the full socket took nothing"
        );
        assert!(!stage.announced());
        assert_eq!(stage.dropped(), 1, "the reply");
        assert_eq!(stage.drops_total(), 2, "the message and the reply");

        wire.borrow_mut().room = 8;
        assert_eq!(push_put(stage, "third"), PushOutcome::Pushed);
        assert!(stage.announced());
        assert_eq!(taken(&wire), ["join", "third"], "CONTROL: room for both");
        assert_eq!(
            decode_join(&wire.borrow().seen[0]).map(|join| join.next_sn_reliable),
            Some(0),
            "the number the message behind it took"
        );
        stage.enqueue(put("first"));
        assert_eq!(push_put(stage, "second"), PushOutcome::Pushed);
        assert_eq!(
            taken(&wire),
            ["join", "third", "first", "second"],
            "one JOIN ahead of the first frame alone"
        );

        let closing_placed = joined(&shut, &SessionLimits::defaults());
        let closing = &closing_placed.core;
        let mut closed = closing_placed.link();
        closed.close();
        assert_eq!(push_put(closing, "first"), PushOutcome::Congested);
        assert!(
            shut.borrow().seen.is_empty(),
            "a link not held open carries nothing"
        );
        assert!(!closing.announced());
    }

    /// A reply offered while the socket has no room is refused, written nowhere and counted
    /// nowhere, so its holder may owe it and offer it again; the same reply offered once there is
    /// room is taken, behind the stage's first JOIN. Turned red by an offer that counts its refusal
    /// as a drop (`GroupTxCore::offer_reply`), or one that answers taken for a reply not written.
    #[test]
    fn a_refused_offer_of_a_reply_is_counted_nowhere_and_taken_once_there_is_room() {
        use crate::group_drive::ReplyOffer;
        use wz_session_core::owned_send::with_send;

        let wire = wire(0);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        let first = put("first");
        let offer = || {
            with_send(&first, stage.declare_form(), |message| {
                stage.offer_reply(&message)
            })
        };
        assert_eq!(offer(), Some(ReplyOffer::Refused));
        assert!(wire.borrow().seen.is_empty(), "nothing written");
        assert_eq!(stage.dropped(), 0, "a refused offer is no drop");
        stage.enqueue(put("second"));
        assert_eq!(
            stage.dropped(),
            1,
            "CONTROL: an admitted reply refused is one"
        );
        wire.borrow_mut().room = 8;
        assert_eq!(offer(), Some(ReplyOffer::Taken));
        assert_eq!(taken(&wire), ["join", "first"]);
        assert_eq!(stage.dropped(), 1, "the reply taken at its second offer");
    }

    /// A query's reply whose own bytes its codec refuses (a schema past its `u8` length) is answered
    /// as the session's `unwritable-reply` says: under `answer-err` the Err in its place leaves the
    /// socket, the datagram the Err of the same envelope leaves as; under `refuse` nothing leaves in
    /// its place. The stage counts it once as a reply not written, not as one dropped for want of
    /// room. Run under each value the build's domain holds.
    ///
    /// Turned red by a stage that answers such a reply as taken, which leaves nothing in its place
    /// under `answer-err`, by a sink that sends its Err under `refuse`, or by one counted as dropped.
    #[cfg(feature = "client-core")]
    #[test]
    fn a_reply_its_codec_refuses_leaves_as_the_err_in_its_place() {
        use wz_session_core::byte_run::ReplyRun;
        use wz_session_core::multicast_reply_sink::{Enqueued, MulticastReply, MulticastReplySink};
        use wz_session_core::policy::{ErrForm, UnwritableReply};
        use wz_session_core::policy_binding::PolicyValue as _;
        use wz_session_core::reply_stage::{
            EncodingParts, PartsBody, PartsKind, ReplyEncoding, ReplyParts,
        };
        use wz_session_core::response_sink::ResponseSink as _;
        use wz_session_core::sample::QosLevel;

        /// The stage, lent to the sink for the test.
        struct Lent<'s, D: PlaceWire>(&'s GroupTxCore<Rt, D>);

        impl<D: PlaceWire> MulticastReplyEnqueue for Lent<'_, D> {
            fn enqueue(&self, send: OwnedSend) {
                self.0.enqueue(send);
            }

            fn enqueue_reply(&self, reply: MulticastReply<'_>) -> Enqueued {
                self.0.enqueue_reply(reply)
            }

            fn count_unwritable_reply(&self) {
                self.0.count_unwritable_reply();
            }
        }

        let schema = [b's'; 300];
        let refused = ReplyParts::new(
            5,
            "demo/stage",
            Some((&[1, 2, 3, 4], 5)),
            QosLevel::DEFAULT,
            PartsKind::Reply {
                body: PartsBody::Put(ReplyRun::of(b"answer")),
                encoding: Some(ReplyEncoding::of(EncodingParts {
                    packed_id: (5 << 1) | 1,
                    schema: Some(&schema),
                })),
                timestamp: None,
                attachment: None,
                source_info: None,
            },
        );
        let answered = |parts: ReplyParts<'_>, unwritable| {
            let wire = wire(8);
            let placed = joined(&wire, &SessionLimits::defaults());
            let stage = &placed.core;
            let form = ErrForm {
                unwritable,
                ..stage.err_form()
            };
            MulticastReplySink::new(Lent(stage), stage.declare_form(), form)
                .send_reply_parts(parts);
            let seen = wire.borrow().seen.clone();
            (seen, stage.counts().unwritable_replies(), stage.dropped())
        };
        let err = ReplyParts {
            kind: PartsKind::Err {
                encoding: None,
                payload: ReplyParts::UNWRITABLE_PAYLOAD,
            },
            ..refused
        };
        for value in UnwritableReply::ALL.iter().copied() {
            if !UnwritableReply::DOMAIN.contains(value) {
                continue;
            }
            let (control, control_unwritable, _) = answered(err, value);
            assert_eq!(control.len(), 2, "CONTROL: the JOIN, then the Err");
            assert_eq!(
                control_unwritable, 0,
                "CONTROL: an Err written is not counted"
            );
            let (sent, unwritable, dropped) = answered(refused, value);
            if value == UnwritableReply::AnswerErr {
                assert_eq!(sent, control, "the refused reply's place holds its Err");
            } else {
                assert!(
                    !sent.contains(&control[1]),
                    "{value:?}: nothing stands in its place"
                );
            }
            assert_eq!(
                (unwritable, dropped),
                (1, 0),
                "{value:?}: counted once, as not written"
            );
        }
    }

    /// A JOIN the stage's holder beaconed is the stage's first JOIN, so the stage sends none of
    /// its own ahead of what follows; a beacon that did not leave is none. Turned red by a beacon
    /// that does not count as the stage's JOIN (a second JOIN would lead the message), or one that
    /// counts where it did not leave.
    #[test]
    fn a_beacon_of_the_holder_is_the_stages_first_join() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert!(!stage.write_join(&mut |_join| false));
        assert!(!stage.announced(), "a beacon that did not leave");
        assert!(stage.write_join(&mut |join| {
            wire.borrow_mut().seen.push(join.to_vec());
            true
        }));
        assert!(stage.announced());
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"]);
    }

    /// A declaration that answers a member's interest is written from its parts, and leaves the
    /// socket as the datagram its owned `Declare`, read back from the one writer's bytes, would.
    /// Turned red by a stage whose writer of a declaration reply writes another message, or frames
    /// it otherwise, than its owned record.
    #[cfg(any(feature = "liveliness-token", feature = "client-subscriber"))]
    #[test]
    fn a_declaration_reply_leaves_as_its_owned_declare_would() {
        use wz_session_core::lent_control::LentDeclaration;
        use wz_session_core::multicast_reply_sink::MulticastReply;
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::owned_send::OwnedSend;

        let reply = LentDeclaration::FinalReply { interest_id: 3 };
        let lent_wire = wire(8);
        let lent_placed = joined(&lent_wire, &SessionLimits::defaults());
        let lent = &lent_placed.core;
        let form = lent.declare_form();
        let owned = reply
            .written_as(form)
            .read_back()
            .expect("a final reply is written");
        lent.enqueue_reply(MulticastReply::Declaration(reply, form));
        let owned_wire = wire(8);
        let by_owned_placed = joined(&owned_wire, &SessionLimits::defaults());
        let by_owned = &by_owned_placed.core;
        by_owned.enqueue(OwnedSend::reliable(NetworkMessage::Declare(
            alloc::boxed::Box::new(owned),
        )));
        assert_eq!(
            taken(&lent_wire),
            ["join", "other"],
            "CONTROL: the reply left, behind the stage's first JOIN"
        );
        assert_eq!(lent_wire.borrow().seen, owned_wire.borrow().seen);
    }

    /// A reply is sent at once, and one the socket has no room for is not waited for: the driver
    /// gives its datagram up once it has its number, which is the transport's drop, and the reply
    /// is refused, not taken, so the group counts it dropped, and lost once, the send place leaving
    /// it out of the messages of the datagram it gave up. The CONTROL is the first reply, which the
    /// socket took. Turned red by a reply that waits on the host, a given-up reply answered taken
    /// (`PlaceState::pushed`), a drop the transport does not count, or a message counted lost
    /// twice (`BatchLoss::answered`).
    #[cfg(not(feature = "multicast-send-hold"))]
    #[test]
    fn a_reply_the_socket_has_no_room_for_is_refused_and_counted_once() {
        let wire = wire(2);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        stage.enqueue(put("first"));
        assert_eq!(stage.drops_total(), 0, "CONTROL: the socket took the first");
        stage.enqueue(put("second"));
        assert_eq!(taken(&wire), ["join", "first"]);
        assert_eq!(wire.borrow().room, 0, "no wait freed room for the second");
        assert_eq!(stage.drops_total(), 1, "the reply given up is refused");
        #[cfg(feature = "link-loss-count")]
        assert_eq!(stage.counts().messages_lost_this_life(), 1, "lost once");
        #[cfg(feature = "transport-stats")]
        assert_eq!(stage.stats().report().tx.n_dropped, 1);
    }

    /// Without the hold, a put the socket has no room for waits on the host inside the send and
    /// leaves there, as zenoh-pico's group send blocks on its socket: nothing is held, so the
    /// counts tell of none, no reply slot is taken, and the JOIN advertises past the put. Turned red
    /// by a put that returns on a full socket, or a held frame a build without the hold answers.
    #[cfg(not(feature = "multicast-send-hold"))]
    #[test]
    fn a_put_the_socket_has_no_room_for_waits_on_it_and_nothing_is_held() {
        // Room for the stage's first JOIN alone.
        let wire = wire(1);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"]);
        assert!(!stage.holds());
        assert!(!stage.counts().holds());
        assert!(!stage.offer_held());
        assert!(stage.has_reply_slot());
        assert_eq!(advertised(stage), 1);
        assert_eq!(stage.drops_total(), 0);
    }

    /// The frame the driver holds takes a reply slot: with `MAX_MULTICAST_REPLIES` stated as one,
    /// a reply while a frame is held is dropped and counted, and one after the frame left is sent.
    /// The JOIN advertises the held frame's number on its lane, and the counts tell a holder that
    /// sends nothing whether a frame is held. Turned red by a quota that does not count the held
    /// frame, a JOIN that advertises past a frame still held, or counts not told of the hold
    /// (`GroupTxCore::with_place`).
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn a_held_frame_takes_a_reply_slot_and_its_number_is_advertised() {
        use wz_session_core::limit_binding::{LimitSpec, Quota};
        use wz_session_core::limits::MaxMulticastReplies;

        let mut limits = SessionLimits::defaults();
        let stated = limits.select_max_multicast_replies(Quota::at_most(1));
        if MaxMulticastReplies::DOMAIN.is_singleton() {
            assert!(stated.is_err(), "a build of one value refuses another");
            return;
        }
        stated.expect("one is inside the domain");

        // Room for the stage's first JOIN alone.
        let wire = wire(1);
        let stage_placed = joined(&wire, &limits);
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert!(stage.holds(), "the socket refused it");
        assert!(
            stage.counts().holds(),
            "the counts tell a holder that sends nothing of the held frame"
        );
        assert_eq!(advertised(stage), 0, "the held frame's number");
        assert!(!stage.has_reply_slot());
        stage.enqueue(put("second"));
        assert_eq!(stage.dropped(), 1);
        wire.borrow_mut().room = 2;
        assert!(!stage.offer_held(), "taken");
        assert!(!stage.counts().holds(), "and of the frame taken");
        assert_eq!(advertised(stage), 1);
        stage.enqueue(put("third"));
        assert_eq!(stage.dropped(), 1);
        assert_eq!(taken(&wire), ["join", "first", "third"]);
    }

    /// A put longer than the group's batch leaves as a chain whose second fragment the pacer
    /// refuses for its gap: the place keeps it, the counts tell its holder when it is due, and it
    /// leaves at that time, not a microsecond before, the due then told gone. Turned red by
    /// counts not told the paced due (`GroupTxCore::with_place`), or a kept fragment that leaves
    /// before it (`GroupLinkDriver::offer`).
    #[cfg(all(feature = "fragment-pacing", feature = "multicast-send-hold"))]
    #[test]
    fn a_paced_fragment_is_kept_and_its_due_told_to_the_holder() {
        let wire = wire(8);
        let stage_placed = joined_paced(&wire);
        let stage = &stage_placed.core;
        // Two fragments: what one datagram carries and some more.
        let long = "x".repeat(usize::from(UDP_GROUP_DATAGRAM) + 100);
        let _ = push_put(stage, &long);
        assert_eq!(fragments_taken(&wire), 1, "the first fragment left");
        assert!(stage.holds(), "the next is kept for its gap");
        assert_eq!(stage.counts().paced_due_us(), Some(1_000));
        wire.borrow_mut().now_us = 999;
        assert!(stage.offer_held(), "a microsecond early: still kept");
        assert_eq!(fragments_taken(&wire), 1);
        wire.borrow_mut().now_us = 1_000;
        assert!(!stage.offer_held(), "taken at its due");
        assert_eq!(fragments_taken(&wire), 2);
        assert_eq!(stage.counts().paced_due_us(), None, "nothing kept");
    }

    /// Without the hold, a fragment the pacer refuses is waited out inside the send, in the host's
    /// hold, as a full socket is waited on: the chain leaves in the call, its second fragment after
    /// the host held for the gap, and nothing is kept, so the counts tell no due a holder would
    /// wake to at every step once it passed. Turned red by a send that waits on the socket for a
    /// gap (`GroupLinkDriver::wait_room`), or counts told the due of a refusal the place kept
    /// nothing of (`GroupTxCore::with_place`).
    #[cfg(all(feature = "fragment-pacing", not(feature = "multicast-send-hold")))]
    #[test]
    fn a_paced_fragment_is_waited_out_in_the_hosts_hold_and_tells_no_due() {
        let wire = wire(8);
        wire.borrow_mut().can_hold = true;
        let stage_placed = joined_paced(&wire);
        let stage = &stage_placed.core;
        // Two fragments: what one datagram carries and some more.
        let long = "x".repeat(usize::from(UDP_GROUP_DATAGRAM) + 100);
        assert_eq!(push_put(stage, &long), PushOutcome::Pushed);
        assert_eq!(fragments_taken(&wire), 2, "the chain left in the call");
        assert_eq!(wire.borrow().held, [1_000], "the gap, held once");
        assert!(!stage.holds());
        assert_eq!(stage.counts().paced_due_us(), None);
    }

    /// A group is left as its holder lets its row go: the transmit state first, whose driver, and
    /// the pace it holds, go with it, so nothing reaches the transport after; then the transport,
    /// which frees the stack's table, and the group is joined again on the same table. Turned red by
    /// a driver that outlives its transmit state, or a transport the leave does not free (the
    /// rejoin would find the table held).
    #[test]
    fn a_left_group_frees_its_place_and_its_driver_goes_first() {
        let wire = wire(8);
        let old = joined(&wire, &SessionLimits::defaults());
        assert_eq!(push_put(&old.core, "first"), PushOutcome::Pushed);
        assert_eq!(wire.borrow().tables, 1);
        let Joined { core, cell } = old;
        drop(core);
        assert_eq!(
            wire.borrow().paces_gone,
            1,
            "the driver went with the transmit state"
        );
        assert_eq!(
            wire.borrow().tables,
            1,
            "CONTROL: the transport is still placed"
        );
        drop(cell);
        assert_eq!(wire.borrow().tables, 0, "the transport left with its place");
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "third"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first", "join", "third"]);
    }

    /// A group over a UDP transport, whose batch is longer than a UDP datagram carries, leaves no
    /// datagram past that: a put longer than it leaves as a chain, or not at all in a build that
    /// cuts no message, and one shorter as one frame. The CONTROL is the group's batch, past the
    /// datagram. Turned red by a transport that names no bound below the batch
    /// (`GroupTransport::frame_budget`), or a state framed by the batch alone.
    #[test]
    fn a_udp_groups_datagrams_carry_no_more_than_a_udp_datagram() {
        let datagram = usize::from(UDP_GROUP_DATAGRAM);
        assert!(
            usize::from(params().batch_size) > datagram,
            "CONTROL: the batch is past the datagram"
        );
        let wire = wire(64);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(wire.borrow().seen.len(), 2, "the JOIN and one frame");
        let long = "x".repeat(datagram + 100);
        let pushed = push_put(stage, &long) == PushOutcome::Pushed;
        let sent = wire.borrow();
        let chain = if pushed { 2 } else { 0 };
        assert_eq!(sent.seen.len(), 2 + chain, "a chain of two, or nothing");
        assert!(sent.seen.iter().all(|sent| sent.len() <= datagram));
    }

    /// A transport whose datagram carries less than the group's batch has the group's frames cut to
    /// it: no datagram the socket takes is longer than the transport's budget, a message longer
    /// than it included. Turned red by a stage framed by the group's batch where its transport
    /// names less (the long message would leave whole).
    #[test]
    fn a_transport_that_carries_less_than_the_batch_has_its_frames_cut_to_it() {
        const BUDGET: u16 = 128;
        let wire = wire(64);
        wire.borrow_mut().budget = Some(BUDGET);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        let long = "x".repeat(4 * usize::from(BUDGET));
        let _ = push_put(stage, &long);
        let sent = wire.borrow();
        assert!(sent
            .seen
            .get(1)
            .is_some_and(|datagram| datagram.ends_with(b"first")));
        assert!(sent
            .seen
            .iter()
            .all(|datagram| datagram.len() <= usize::from(BUDGET)));
    }

    /// What the group sends is counted where its receives are: each message of the session and
    /// each reply sent is one network message. Turned red by a send or a reply not counted.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn each_message_and_reply_sent_is_counted_once() {
        use wz_session_core::stats::StatMedium;

        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        stage.enqueue(put("second"));
        assert_eq!(stage.stats().report().tx.n_msgs_on(StatMedium::Net), 2);
    }

    /// A batch window holds the session's messages in one frame until it is flushed. Turned red
    /// by a window that lets a message leave alone, or a flush that leaves the frame open.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_batch_window_holds_its_messages_in_one_frame_until_the_flush() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        stage.batch_start();
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(push_put(stage, "second"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join"], "the stage's first JOIN alone");
        stage.batch_flush();
        assert_eq!(
            taken(&wire),
            ["join", "second"],
            "one frame, ending in the second"
        );
        assert_eq!(advertised(stage), 1, "one number for the frame");
        stage.batch_stop();
        assert_eq!(push_put(stage, "third"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "second", "third"]);
    }

    /// Send a put of `payload`, riding a frame left open where `coalesce`
    /// (`GroupTxCore::push_riding`): what the push answered, and whether a frame is left open.
    #[cfg(feature = "group-tx-coalesce")]
    fn coalesced_put<D: PlaceWire>(
        stage: &GroupTxCore<Rt, D>,
        payload: &str,
        coalesce: bool,
    ) -> (PushOutcome, bool) {
        let meta = wz_session_core::metadata::PushMetadata::default();
        let open = core::cell::Cell::new(false);
        let outcome = wz_session_core::multicast_tx::multicast_tx_publication(
            wz_session_core::declare_form::GroupKey::literal("demo/stage"),
            wz_session_core::sample::SampleKind::Put,
            payload.as_bytes(),
            &meta,
            true,
            Priority::DEFAULT,
            |message| {
                let (outcome, left) = stage.push_riding(message, coalesce);
                open.set(left);
                outcome
            },
        );
        (outcome, open.get())
    }

    /// A message that coalesces leaves its frame open for the messages after it, which join it,
    /// and the holder's next step sends that frame as one datagram; one that does not coalesce
    /// leaves as it is sent; and a frame a batch window holds is the window's, which the step
    /// leaves alone. The CONTROL is the message that does not coalesce. Turned red by a coalescing
    /// message that leaves alone (the ride of `GroupTxCore::push_riding`), by a step that does not
    /// send the open frame, or sends a window's (`GroupTxCore::offer_held`).
    #[cfg(feature = "group-tx-coalesce")]
    #[test]
    fn a_message_that_coalesces_leaves_with_the_holders_next_step() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(
            coalesced_put(stage, "first", false),
            (PushOutcome::Pushed, false),
            "CONTROL: per put"
        );
        assert_eq!(taken(&wire), ["join", "first"]);
        assert_eq!(
            coalesced_put(stage, "second", true),
            (PushOutcome::Pushed, true)
        );
        assert_eq!(
            coalesced_put(stage, "third", true),
            (PushOutcome::Pushed, true)
        );
        assert_eq!(taken(&wire), ["join", "first"], "the frame left open");
        assert!(!stage.offer_held(), "nothing refused");
        assert_eq!(
            taken(&wire),
            ["join", "first", "third"],
            "one frame, ending in the third"
        );
        assert_eq!(advertised(stage), 2, "one number for the frame");
        assert!(!stage.offer_held());
        assert_eq!(
            taken(&wire).len(),
            3,
            "a step with no frame open sends none"
        );
        stage.batch_start();
        assert_eq!(
            coalesced_put(stage, "first", true),
            (PushOutcome::Pushed, false),
            "a frame the window holds"
        );
        assert!(!stage.offer_held());
        assert_eq!(taken(&wire).len(), 3, "the step leaves the window's frame");
        stage.batch_stop();
        assert_eq!(taken(&wire), ["join", "first", "third", "first"]);
    }

    /// A group's counts keep the width of what they count, a `u32` for each conduit's drops, the
    /// replies dropped and the replies their codec refused, the datagrams the stack lost and the
    /// messages those held, of every kind and of data, flags for its JOIN and its kept datagram,
    /// and with `fragment-pacing` the microseconds its paced fragment is due at, a `u64`, so the
    /// counts take the room they took before they were read by holders that send nothing, padded
    /// to the widest of them. Turned red by counts held in 64-bit words (`GroupTxCounts`,
    /// `SessionRuntime::Count`).
    #[test]
    fn a_groups_counts_keep_the_width_of_what_they_count() {
        let counts = crate::group_drive::GroupTxCounts::<Rt>::default();
        let replies = 2;
        let lost = 1
            + usize::from(cfg!(feature = "link-loss-count"))
            + usize::from(cfg!(feature = "link-loss-detail"));
        let flags = 1;
        let kept = Priority::NUM + replies + lost + flags;
        let due = usize::from(cfg!(feature = "fragment-pacing")) * core::mem::size_of::<u64>();
        let room = (kept * core::mem::size_of::<u32>() + due)
            .next_multiple_of(core::mem::align_of_val(&counts));
        assert!(
            core::mem::size_of_val(&counts) <= room,
            "a u32 for each count, one for the flags and the due's u64, {} bytes of {room}",
            core::mem::size_of_val(&counts)
        );
        counts.count_drop(Priority::DEFAULT);
        assert_eq!(
            (counts.drops(Priority::DEFAULT), counts.drops_total()),
            (1, 1)
        );
    }

    /// A datagram the stack failed is lost, counted once where holders that send nothing read it,
    /// and the next message leaves in a frame of its own; its message is answered as sent, as the
    /// group's sender counts what it handed its socket. Turned red by a failed send kept for the
    /// next write, counted by no one (`TxWire::offer`), or answered lost (`TxWire::TELLS_LOSS`).
    #[test]
    fn a_datagram_the_stack_failed_is_counted_lost_once() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        wire.borrow_mut().fail = true;
        assert_eq!(push_put(stage, "second"), PushOutcome::Pushed);
        assert_eq!(stage.lost(), 1);
        wire.borrow_mut().fail = false;
        assert_eq!(push_put(stage, "third"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first", "third"]);
        assert_eq!(stage.lost(), 1);
    }

    /// Each message the group accepted and did not put on the wire is lost once: the message of a
    /// datagram the stack failed, and one dropped before a frame took it, while the datagrams the
    /// stack failed are counted apart. The CONTROL is the put the socket took, which loses none.
    /// Turned red by a datagram whose messages the send place does not tell
    /// (`TxWire::lost_messages`), or a sum that leaves out the drops
    /// (`GroupTxCounts::messages_lost_this_life`).
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn lost_messages_of_a_group_are_each_message_its_link_did_not_carry() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(
            stage.counts().messages_lost_this_life(),
            0,
            "CONTROL: the socket took it"
        );
        wire.borrow_mut().fail = true;
        assert_eq!(push_put(stage, "second"), PushOutcome::Pushed);
        assert_eq!(
            (stage.lost(), stage.counts().messages_lost_this_life()),
            (1, 1),
            "one datagram failed, holding one message"
        );
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(
            stage.counts().framed_data_lost_this_life(),
            1,
            "a put a frame had taken"
        );
        wire.borrow_mut().fail = false;
        stage.counts().count_drop(Priority::DEFAULT);
        assert_eq!(push_put(stage, "third"), PushOutcome::Pushed);
        assert_eq!(
            stage.counts().messages_lost_this_life(),
            2,
            "the dropped message too, and nothing for the one taken"
        );
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(
            stage.counts().framed_data_lost_this_life(),
            1,
            "a message dropped before a frame took it is none of these"
        );
    }

    /// A transport whose session ended carries nothing sent on it from then, though the half that
    /// sends is not let go of yet: a put after the end leaves nothing on the socket, nor a JOIN
    /// ahead of it, and the link answers that it is not open. The CONTROL is the put before the
    /// end, which leaves behind the stage's first JOIN. Turned red by a send half that carries
    /// what is sent past its session's end until it is let go of (`GroupLink::end`).
    #[test]
    fn nothing_leaves_a_transport_whose_session_ended() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = &stage_placed.core;
        assert_eq!(push_put(stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"], "CONTROL: before the end");
        let link = stage_placed.link();
        assert!(link.is_open());
        link.end();
        assert!(!link.is_open(), "the ended session's link carries nothing");
        let _ = push_put(stage, "second");
        assert_eq!(taken(&wire), ["join", "first"], "nothing after the end");
    }

    /// A link is lost once a send finds its carrier down or its session ended, let go of or not,
    /// and it carries nothing from then: its carrier up again does not bring it back. The CONTROLs
    /// are the opened link, the one whose datagram alone failed, and one its session has not opened
    /// yet. Turned red by `GroupSender::send_now` leaving a link its send lost for the session's
    /// step to end, by one that ends it at a datagram's loss alone, or by `GroupLink::lost` reading
    /// the link's open flag.
    #[test]
    fn a_link_is_lost_once_a_send_finds_its_carrier_down_or_its_session_ended() {
        let sent_wire = wire(8);
        let placed = joined(&sent_wire, &SessionLimits::defaults());
        let link = placed.link();
        assert!(!link.lost(), "CONTROL: open, its carrier up");
        sent_wire.borrow_mut().fail = true;
        let _ = push_put(&placed.core, "alone");
        let failed_alone = sent_wire.borrow().failed;
        assert!(failed_alone > 0, "CONTROL: the stack failed the send");
        assert!(!link.lost(), "CONTROL: the datagram alone was lost");
        sent_wire.borrow_mut().down = true;
        let _ = push_put(&placed.core, "refused");
        assert!(
            sent_wire.borrow().failed > failed_alone,
            "the stack was asked with its carrier down"
        );
        assert!(link.lost(), "its send found the carrier down");
        assert!(!link.is_open(), "a lost link carries nothing");
        {
            let mut wire = sent_wire.borrow_mut();
            wire.fail = false;
            wire.down = false;
        }
        let before = taken(&sent_wire);
        let _ = push_put(&placed.core, "after");
        assert_eq!(taken(&sent_wire), before, "nothing leaves a lost link");
        let mut held = link;
        held.close();
        assert!(link.lost(), "a link let go of after its loss stays lost");

        let other = wire(8);
        let socket = Socket::join(&other).expect("the stack's table is free");
        let cell = alloc::boxed::Box::new(GroupLinkCell::new(socket));
        // SAFETY: the box does not move and outlives the handle, which nothing else holds.
        let unopened = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
        assert!(!unopened.lost(), "CONTROL: one not opened has lost nothing");
        unopened.end();
        assert!(unopened.lost(), "its session ended");
    }

    /// A group's counts reach its partitions of a node's registry only from the moment the
    /// registry asks for them, beside the session's counters, which count everything; a member
    /// that left is handed out once, with its link closed. The CONTROL is the read before the ask,
    /// which finds no partitions. Turned red by partitions that count before the ask, a departure
    /// kept for every read, or a count that skips the session's counters.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_groups_counts_reach_its_partitions_only_once_a_registry_asks() {
        use wz_session_core::face_table::PeerFacts;
        use wz_session_core::multicast_peer_lost::{MulticastPeerLost, MulticastPeerLostReason};
        use wz_session_core::multicast_stats::{
            GroupPartitions, GroupStats, MulticastStatsRecorder,
        };
        use wz_session_core::session_zid::SessionZid;
        use wz_session_core::stats_registry::MulticastMetrics;

        const SOURCE: &str = "udp/192.0.2.1:7447";
        const GROUP: &str = "udp/239.7.7.7:7447";
        let stats = GroupStats::<Rt>::default();
        stats.datagram_sent(40, 2);
        assert!(
            stats.partitions().is_none(),
            "CONTROL: a group no registry asked for keeps none"
        );
        stats.count_into(GroupPartitions::new(SOURCE, GROUP));
        stats.datagram_sent(30, 1);
        stats.peer_arrived(&PeerFacts {
            zid: SessionZid::from_array([0xaa]),
            addr: core::net::SocketAddr::from(([192, 0, 2, 9], 7447)),
            whatami: WhatAmI::Peer,
        });
        let mut expected = MulticastMetrics::new(SOURCE, GROUP);
        expected.sent(30, 1);
        expected.peer_joined(&[0xaa], WhatAmI::Peer);
        let (metrics, departed) = stats
            .partitions()
            .expect("the partitions a registry asked for");
        assert_eq!(metrics, expected, "what was counted after the ask, alone");
        assert!(departed.is_empty());
        assert_eq!(
            stats.report().tx.bytes,
            70,
            "the session's counters count both"
        );

        stats.peer_lost(&MulticastPeerLost {
            peer: SessionZid::from_array([0xaa]),
            reason: MulticastPeerLostReason::Closed,
            sender: 0,
        });
        let left = expected.peer_left(&[0xaa]).expect("the member joined");
        let (metrics, departed) = stats.partitions().expect("still kept");
        assert_eq!(metrics, expected);
        assert_eq!(departed, [(alloc::vec![0xaa], left)]);
        assert!(
            stats.partitions().expect("still kept").1.is_empty(),
            "a departure is handed out once"
        );
    }
}
