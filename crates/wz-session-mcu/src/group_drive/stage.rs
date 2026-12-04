// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's transmission stage on the heap profile: a handle on the group's transmit
//! state (`super::GroupTxCore`), which the holder places where it keeps the group's row beside the
//! group's transport (`GroupLinkCell`), shared by the group's face, its reply sinks and its pump. No
//! allocation is made for a join.
//!
//! A message of the session is sent through the walk on the thread that sends it, as zenoh-pico's
//! put writes a multicast message on its caller's thread
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`):
//! its conduit locked, its frame numbered and handed to the driver, which offers it to the socket
//! from where it was encoded and waits, or holds it, as the build's `multicast-send-hold` says
//! (`super::GroupDriver`). Nothing is queued between the walk and the socket, so the group's JOIN
//! advertises the numbers the walk handed over, less the frame the driver holds.
//!
//! The group's pump reads the stage through [`GroupTxAnswers`]: the held frame it offers again
//! first, the numbers its JOIN advertises, the reply slots its pull seam fills, and the counters
//! the group's sends and receives are counted into.

use core::cell::{Cell, RefCell};
use core::marker::PhantomData;
use core::net::SocketAddr;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, Ordering};

use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::SessionRuntime;
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;
use wz_session_core::owned_send::{with_send, OwnedSend};
use wz_session_core::qos::Priority;
#[cfg(feature = "transport-stats")]
use wz_session_core::stats::TransportStats;
use wz_session_core::transport_tx::OutboundMessage;
use wz_session_core::tx_deadline::PushOutcome;

use super::{
    GroupDriver, GroupPort, GroupTxAnswers, GroupTxCore, GroupTxCounts, GroupTxPace, HeldFrame,
    JoinCells,
};

/// A group's transmission stage: a handle on the transmit state (`GroupTxCore`) over the runtime
/// `R` it is made in and the typed handle `D` on the driver it sends through, which the holder
/// placed where it keeps the group's row. Copied, it is the same stage: the face holds one copy,
/// the group's reply sinks others, and the pump reads it through [`Self::answers`].
pub struct GroupTxStage<'t, R: SessionRuntime, D> {
    at: NonNull<GroupTxCore<R, D>>,
    held: PhantomData<&'t GroupTxCore<R, D>>,
}

impl<R: SessionRuntime, D> Clone for GroupTxStage<'_, R, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: SessionRuntime, D> Copy for GroupTxStage<'_, R, D> {}

impl<'t, R: SessionRuntime, D> GroupTxStage<'t, R, D> {
    /// The stage of a transmit state borrowed for `'t`.
    pub fn of(core: &'t GroupTxCore<R, D>) -> Self {
        Self {
            at: NonNull::from(core),
            held: PhantomData,
        }
    }

    /// The stage of the transmit state at `core`, which the holder placed where it keeps the
    /// group's row and lends to whatever outlives any borrow it could name (the group's session
    /// task, its reply sinks).
    ///
    /// # Safety
    ///
    /// The state lies whole at `core` and does not move for as long as the stage, or any copy of
    /// it, is used; every other reference to it is a shared one, as the state is written through
    /// shared references alone.
    pub unsafe fn at(core: NonNull<GroupTxCore<R, D>>) -> Self {
        Self {
            at: core,
            held: PhantomData,
        }
    }

    /// The transmit state.
    fn core(&self) -> &'t GroupTxCore<R, D> {
        // SAFETY: the state lies whole at `at` for `'t` (`Self::of`, `Self::at`), reached through
        // shared references alone.
        unsafe { self.at.as_ref() }
    }
}

impl<'t, R: SessionRuntime, D: HeldFrame> GroupTxStage<'t, R, D> {
    /// The stage as its pump reads it.
    pub fn answers(&self) -> &'t dyn GroupTxAnswers
    where
        R: 'static,
        D: 'static,
    {
        self.core()
    }

    /// Send `message`, a message of the session lent for the call (its body written by its
    /// encoder where the frame is built), within the message's own wait for room: pushed, it is
    /// counted as one network message of its count's class; congested, or dropped at once behind
    /// another sender of its conduit, it is a drop of its conduit; refused by its codec, it is
    /// answered so. A send on a group whose link the session no longer holds is lost with the link
    /// and answered pushed, as a multicast transport closes nothing on one. The stage's first
    /// message leaves behind its JOIN, sent at once ahead of it; one whose JOIN cannot leave now
    /// is a drop of its conduit, answered congested.
    pub fn push_encoded(&self, message: &OutboundMessage<'_>) -> PushOutcome {
        let inner = self.core();
        let conduit = inner.tx.conduit_of(message.outbound.conduit.priority);
        if !inner.lead() {
            inner.count_drop(conduit);
            return PushOutcome::Congested;
        }
        let outcome = inner
            .tx
            .send(message.outbound, message.body)
            .unwrap_or(PushOutcome::Pushed);
        match outcome {
            PushOutcome::Pushed => inner.count_sent(conduit, &message.count),
            PushOutcome::Congested | PushOutcome::Held => inner.count_drop(conduit),
            PushOutcome::Refused(_) => {}
        }
        inner.note_held();
        outcome
    }

    /// Whether a sender holds one of the group's conduits now ([`GroupTxCore::sending`]).
    pub fn sending(&self) -> bool {
        self.core().sending()
    }

    /// Whether the driver holds a frame the socket refused.
    pub fn holds(&self) -> bool {
        GroupTxAnswers::holds(self.core())
    }

    /// Offer the frame the driver holds to the socket again, without waiting: whether it is still
    /// refused ([`GroupTxAnswers::offer_held`]).
    pub fn offer_held(&self) -> bool {
        GroupTxAnswers::offer_held(self.core())
    }

    /// Hand `send` the group's JOIN as the state states it now: whether it left
    /// ([`GroupTxAnswers::write_join`]).
    pub fn write_join(&self, send: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        GroupTxAnswers::write_join(self.core(), send)
    }

    /// Offer `datagram`, a transport message no frame carries (the group's JOIN, its Close), to the
    /// socket through the driver now, without waiting and holding nothing: whether the socket took
    /// it ([`HeldFrame::send_unframed`]).
    pub fn send_unframed(&self, datagram: &[u8]) -> bool {
        self.core().driver().send_unframed(datagram)
    }

    /// What the state counts and tells of itself, which a holder that sends nothing reads.
    pub fn counts(&self) -> &'t GroupTxCounts<R> {
        self.core().counts()
    }

    /// How many messages of `priority` the session put on the group were dropped for want of
    /// room within their wait.
    pub fn drops(&self, priority: Priority) -> u32 {
        self.core().drops(priority)
    }

    /// How many replies were dropped for want of a slot or of room on the socket.
    pub fn dropped(&self) -> u32 {
        GroupTxAnswers::dropped(self.core())
    }

    /// Every message the group dropped before it took a frame number
    /// ([`GroupTxCore::drops_total`]).
    pub fn drops_total(&self) -> u32 {
        self.core().drops_total()
    }

    /// The counters the group's sends and receives are counted into, where the transmit state
    /// lies, which a holder that sends nothing reads.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &'t TransportStats {
        GroupTxAnswers::stats(self.core())
    }

    /// Send `message`, a reply lent for the call, at once: admitted by the quota, or dropped and
    /// counted ([`GroupTxAnswers::admit_reply`]).
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn admit_reply(&self, message: &OutboundMessage<'_>) {
        GroupTxAnswers::admit_reply(self.core(), message);
    }

    /// Open the batch window (zenoh-pico `zp_batch_start` on a multicast transport).
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&self) {
        self.core().batch_start();
    }

    /// Hand every conduit's open frame to the driver and keep the window open (zenoh-pico
    /// `zp_batch_flush`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush(&self) {
        GroupTxAnswers::batch_flush(self.core());
    }

    /// Close the batch window and hand every conduit's open frame to the driver (zenoh-pico
    /// `zp_batch_stop`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        self.core().batch_stop();
    }

    /// Send the group's JOIN ahead of whatever is sent through the stage after it, as zenoh-pico
    /// pushes a JOIN before it answers a member's interest
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`):
    /// a member that has not admitted this session yet admits it from the JOIN, and so takes the
    /// answers behind it, which it would drop as frames of no member. Sent at once, so an answer
    /// sent at once follows it; where the socket has no room for it now, asked of the session's
    /// next step through `cells` (`JoinCells::ask_join`), which sends it once there is room.
    pub fn join_ahead<X: ?Sized>(&self, cells: &JoinCells<X>) {
        if !self.core().join_at_once() {
            cells.ask_join();
        }
    }

    /// Whether a JOIN of the group left through this stage ([`GroupTxCore::announced`]).
    pub fn announced(&self) -> bool {
        self.core().announced()
    }
}

impl<R: SessionRuntime, D: HeldFrame> GroupTxCore<R, D> {
    /// The first, fallible half of a group's join: its driver made over `link` (the transport the
    /// holder placed, which the group's session opens), sending on the link and waiting on the
    /// socket's room with what `pace` makes of the link's sender, and held by `hold` as a link of
    /// the session's set, by one owner (`wz_runtime_coop::session_drive::HoldsLink`) in a row of
    /// its own, which hands back the place the stage's walk sends through, of the runtime's place
    /// for its links (`R::LinkPlace`), and the typed handle the stage reads the driver by, which
    /// keeps the driver (`wz_runtime_coop::owned_session::place_held`): where the set holds the
    /// driver as one of its own kinds, the stage's walk is the links' own. A transport whose
    /// datagram carries less than the group's batch (a raw Ethernet frame) has the driver's slots
    /// cut to it. `None` when `hold` found no cell for the driver or its row. The state itself is
    /// made by the infallible half ([`HeldDriver::placed`]), so a holder that keeps one state in
    /// place lets the state before go only once the join can no longer be refused, and writes the
    /// new one where it lies.
    ///
    /// # Safety
    ///
    /// The driver `hold` answers keeps the gate the place beside it names where it lies until the
    /// driver is dropped ([`GroupTxCore::placed`]), as `place_held`'s pair does.
    pub unsafe fn hold_driver<T, P>(
        link: GroupLink<T>,
        params: &MulticastParams,
        pace: impl FnOnce(GroupSender<T>) -> P,
        hold: impl FnOnce(GroupDriver<T, P>) -> Option<(R::LinkPlace, D)>,
    ) -> Option<HeldDriver<R, D>>
    where
        T: GroupTransport + 'static,
        P: GroupTxPace + 'static,
    {
        let framed = params.framed_to(link.frame_budget());
        let batch = framed.as_ref().unwrap_or(params).batch_size;
        let driver = GroupDriver::new(link.sender(), pace(link.sender()), usize::from(batch));
        let (place, driver) = hold(driver)?;
        Some(HeldDriver {
            place,
            driver,
            framed,
        })
    }
}

/// A group's driver held as a link of the session's set ([`GroupTxCore::hold_driver`]): the place
/// the state's walk sends through, the typed handle that keeps the driver, and the group's
/// parameters cut to the transport's datagram where it carries less than the group's batch.
pub struct HeldDriver<R: SessionRuntime, D> {
    place: R::LinkPlace,
    driver: D,
    framed: Option<MulticastParams>,
}

impl<R: SessionRuntime, D: HeldFrame> HeldDriver<R, D> {
    /// The second, infallible half of a group's join: the transmit state of the group `params`
    /// describes over the held driver, its frames cut as the driver's slots were, its replies held
    /// to the `MAX_MULTICAST_REPLIES` of `limits`, and its JOIN stating `params`.
    #[inline]
    pub fn placed(self, params: &MulticastParams, limits: &SessionLimits) -> GroupTxCore<R, D> {
        let Self {
            place,
            driver,
            framed,
        } = self;
        let framing = framed.as_ref().unwrap_or(params);
        // SAFETY: the pair `hold` answered keeps the place's gate as long as its driver
        // (`GroupTxCore::hold_driver`'s contract).
        unsafe { GroupTxCore::placed(place, driver, params, framing, limits) }
    }
}

impl<R: SessionRuntime, D: HeldFrame> MulticastReplyEnqueue for GroupTxStage<'_, R, D> {
    // Framed as a link frames its owned sends (`owned_send::with_send`).
    fn enqueue(&self, send: OwnedSend) {
        let _ = with_send(&send, |message| self.core().admit_reply(&message));
    }

    // Written from where the reply lies into the frame by the writer of its kind, as a link's
    // writer writes it: no owned record of it is built, and no copy of it is made on the heap.
    #[inline(always)]
    fn enqueue_reply(&self, reply: wz_session_core::multicast_reply_sink::MulticastReply<'_>) {
        let _ = reply.encoded(|message| self.core().admit_reply(message));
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
    /// Whether the session that held the transport ended ([`GroupLink::end`]): written by the
    /// session's reader as the session ends, with no hold of the half that sends, and read by
    /// whoever holds that half, which carries nothing from then, though it is let go of only by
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
    /// ended.
    fn carries(&self) -> bool {
        self.open.get() && !self.ended.load(Ordering::Acquire)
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
        self.cell().ended.store(true, Ordering::Release);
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

// The sender is the port of the stage's driver: what the walk hands it leaves on the socket the
// face shares, from whichever task sends.
impl<T: GroupTransport> GroupPort for GroupSender<T> {
    fn send_now(&self, datagram: &[u8]) -> Option<GroupSend> {
        let cell = self.cell();
        if !cell.carries() {
            return None;
        }
        let mut transport = cell.transport.try_borrow_mut().ok()?;
        let sent = transport.try_send_to_group(datagram);
        Some(sent)
    }
}

impl<T: GroupTransport> GroupSender<T> {
    /// Whether the session holds the transport open: a group whose session let it go, or ended, is
    /// written by nothing, so nothing waits for its socket.
    pub fn is_open(&self) -> bool {
        self.cell().carries()
    }
}

impl<T: GroupTransport> GroupLink<T> {
    /// Let the transport go if it was opened and is not let go of yet, whether its session ended
    /// or not: what the holder of the half that sends does once, however often it is asked.
    pub fn let_go(&mut self) {
        if self.cell().open.get() {
            self.close();
        }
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

    fn give_back_rx(&mut self) -> Option<wz_session_core::byte_cells::ByteBuf> {
        self.cell().transport.borrow_mut().give_back_rx()
    }

    fn frame_budget(&self) -> Option<u16> {
        self.cell().transport.borrow().frame_budget()
    }
}

#[cfg(test)]
mod tests {
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
    use wz_runtime_coop::session_drive::HoldsLink;
    use wz_runtime_coop::{ClockSource, CoopRuntime};
    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::join_decode::decode_join;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::link::BoxedLinkDriver;
    use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher, TableRef};
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::multicast_params::{GroupJoinRule, MulticastDriveConfig, MulticastParams};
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

    use super::super::HeldFrame;
    use super::{GroupLink, GroupLinkCell, GroupSender, GroupTxCore, GroupTxPace, GroupTxStage};
    use crate::group_drive::MulticastPump;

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
    /// where that is less than the group's batch.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
        room: usize,
        tables: usize,
        budget: Option<u16>,
        /// How many of the drivers' paces were let go of, each with its driver.
        paces_gone: usize,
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
            true
        }

        // The beacon leaves this way, whatever room there is: what it advertises is what is read.
        fn send_to_group(&mut self, datagram: &[u8]) {
            self.0.borrow_mut().seen.push(datagram.to_vec());
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            let mut wire = self.0.borrow_mut();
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

        fn frame_budget(&self) -> Option<u16> {
            self.0.borrow().budget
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
            0
        }

        fn wait_writable(&self, _wait_us: u64) -> bool {
            self.wire.borrow_mut().room += 1;
            true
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
            join_rule: GroupJoinRule::Pico,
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
        cell: alloc::boxed::Box<GroupLinkCell<Socket>>,
    }

    impl<D> Joined<D> {
        /// The handle on the transport the face and the session hold.
        fn link(&self) -> GroupLink<Socket> {
            // SAFETY: the cell is boxed, so it does not move, and the transmit state that holds its
            // sender is let go of first (the fields' order).
            unsafe { GroupLink::at(core::ptr::NonNull::from(&*self.cell)) }
        }
    }

    /// The group joined on `wire` as a holder joins it: its transport placed and opened, and the
    /// transmit state over a driver that sends on it, both placed as a holder places them in the
    /// group's row.
    fn joined(
        wire: &Rc<RefCell<Wire>>,
        limits: &SessionLimits,
    ) -> Joined<impl HeldFrame + 'static> {
        let socket = Socket::join(wire).expect("the stack's table is free");
        let cell = alloc::boxed::Box::new(GroupLinkCell::new(socket));
        // SAFETY: as for `Joined::link`: the box does not move and outlives the transmit state.
        let mut link = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
        let gates = wz_runtime_coop::gates::new_gates().expect("the heap has room");
        let hold = |driver| {
            // SAFETY: the pair goes whole to the transmit state, which lets the place go before the
            // hold (`GroupTxCore::placed`), whose count keeps the table.
            unsafe {
                wz_runtime_coop::owned_session::place_held::<
                    _,
                    dyn BoxedLinkDriver,
                    wz_runtime_coop::sync::Shared,
                >(
                    <dyn BoxedLinkDriver as HoldsLink<_, _>>::hold(driver)?,
                    &gates,
                )
            }
        };
        // SAFETY: `hold` answers `place_held`'s pair, whose typed hold keeps the place's gate.
        let core = unsafe {
            GroupTxCore::<Rt, _>::hold_driver(
                link,
                &params(),
                |link| Host {
                    wire: Rc::clone(wire),
                    link,
                },
                hold,
            )
        }
        .expect("the heap takes the driver")
        .placed(&params(), limits);
        assert!(link.open());
        Joined { core, cell }
    }

    fn put(payload: &str) -> OwnedSend {
        multicast_put_literal("demo/stage", payload.as_bytes()).expect("a put")
    }

    /// Send a put of `payload` on the group's test key, written from its parts, as the group's
    /// publish sends one.
    fn push_put<D: HeldFrame>(stage: &GroupTxStage<Rt, D>, payload: &str) -> PushOutcome {
        wz_session_core::multicast_tx::multicast_tx_publication(
            wz_session_core::declare_form::GroupKey::literal("demo/stage"),
            wz_session_core::sample::SampleKind::Put,
            payload.as_bytes(),
            &wz_session_core::metadata::PushMetadata::default(),
            true,
            Priority::DEFAULT,
            |message| stage.push_encoded(message),
        )
        .expect("a put")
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
    fn advertised<D: HeldFrame + 'static>(stage: &GroupTxStage<Rt, D>) -> u64 {
        let params = params();
        let mut on = MulticastTxConduits::new(sn::mask_from_res(params.seq_num_res));
        stage.answers().advertised(&mut on);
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(advertised(&stage), 0);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert_eq!(push_put(&stage, "second"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first", "second"]);
        assert_eq!(advertised(&stage), 2);
        assert_eq!(stage.drops_total(), 0);
    }

    /// A JOIN sent ahead of what follows leaves at once, before a message sent through the stage
    /// after it, and advertises the number that message takes, so a member that admits the group
    /// from the JOIN takes the message; no step owes another JOIN for it. Turned red by a JOIN left
    /// to the session's next step while what follows leaves at once
    /// (`GroupTxStage::join_ahead`), or one that advertises another number.
    #[test]
    fn a_join_ahead_leaves_before_what_follows_and_advertises_its_number() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = GroupTxStage::of(&stage_placed.core);
        let shared = crate::group_drive::JoinCells::new(());
        stage.join_ahead(&shared);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"]);
        let joins: Vec<u64> = wire
            .borrow()
            .seen
            .iter()
            .filter_map(|datagram| decode_join(datagram).map(|join| join.next_sn_reliable))
            .collect();
        assert_eq!(joins, [0], "the number the message behind it took");
        assert_eq!(advertised(&stage), 1, "CONTROL: the message took 0");
        assert!(!shared.take_join_ask(), "no step owes another JOIN");
    }

    /// A stage is a pointer to the transmit state its holder placed, no allocation of its own:
    /// copies reach the one state, so what one copy sends the other's JOIN advertises, and the
    /// state is read where it lies. Turned red by a stage that owns or copies its state (a copy
    /// would advertise 0), or one that is more than a pointer.
    #[test]
    fn a_stage_is_a_pointer_to_the_state_its_holder_placed() {
        let wire = wire(8);
        let placed = joined(&wire, &SessionLimits::defaults());
        let stage = GroupTxStage::of(&placed.core);
        let copy = stage;
        assert_eq!(
            core::mem::size_of_val(&stage),
            core::mem::size_of::<usize>()
        );
        assert_eq!(push_put(&copy, "first"), PushOutcome::Pushed);
        assert_eq!(advertised(&stage), 1, "the copy's send is the stage's");
        assert!(core::ptr::eq(
            stage.answers() as *const dyn super::GroupTxAnswers as *const u8,
            core::ptr::addr_of!(placed.core).cast::<u8>()
        ));
    }

    /// A JOIN the full socket has no room for, or that a link the session no longer holds open
    /// cannot carry, is asked of the session's next step instead, and nothing leaves. The CONTROL
    /// is the same stage once the socket has room, whose JOIN leaves at once. Turned red by a
    /// JOIN that is lost when it cannot leave now, or one asked of the step as well as sent.
    #[test]
    fn a_join_ahead_that_cannot_leave_now_is_asked_of_the_step() {
        let wire = wire(0);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = GroupTxStage::of(&stage_placed.core);
        let mut link = stage_placed.link();
        let shared = crate::group_drive::JoinCells::new(());
        stage.join_ahead(&shared);
        assert!(
            wire.borrow().seen.is_empty(),
            "the full socket took nothing"
        );
        assert!(shared.take_join_ask(), "the step owes the JOIN");

        wire.borrow_mut().room = 1;
        stage.join_ahead(&shared);
        assert_eq!(
            taken(&wire),
            ["join"],
            "CONTROL: a socket with room takes it"
        );
        assert!(!shared.take_join_ask());

        wire.borrow_mut().room = 1;
        link.close();
        stage.join_ahead(&shared);
        assert_eq!(taken(&wire), ["join"], "a closed link carries nothing");
        assert!(shared.take_join_ask(), "the step owes the JOIN");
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Congested);
        stage.enqueue(put("second"));
        assert!(
            wire.borrow().seen.is_empty(),
            "the full socket took nothing"
        );
        assert!(!stage.announced());
        assert_eq!(stage.dropped(), 1, "the reply");
        assert_eq!(stage.drops_total(), 2, "the message and the reply");

        wire.borrow_mut().room = 8;
        assert_eq!(push_put(&stage, "third"), PushOutcome::Pushed);
        assert!(stage.announced());
        assert_eq!(taken(&wire), ["join", "third"], "CONTROL: room for both");
        assert_eq!(
            decode_join(&wire.borrow().seen[0]).map(|join| join.next_sn_reliable),
            Some(0),
            "the number the message behind it took"
        );
        stage.enqueue(put("first"));
        assert_eq!(push_put(&stage, "second"), PushOutcome::Pushed);
        assert_eq!(
            taken(&wire),
            ["join", "third", "first", "second"],
            "one JOIN ahead of the first frame alone"
        );

        let closing_placed = joined(&shut, &SessionLimits::defaults());
        let closing = GroupTxStage::of(&closing_placed.core);
        let mut closed = closing_placed.link();
        closed.close();
        assert_eq!(push_put(&closing, "first"), PushOutcome::Congested);
        assert!(
            shut.borrow().seen.is_empty(),
            "a link not held open carries nothing"
        );
        assert!(!closing.announced());
    }

    /// A JOIN the stage's holder beaconed is the stage's first JOIN, so the stage sends none of
    /// its own ahead of what follows; a beacon that did not leave is none. Turned red by a beacon
    /// that does not count as the stage's JOIN (a second JOIN would lead the message), or one that
    /// counts where it did not leave.
    #[test]
    fn a_beacon_of_the_holder_is_the_stages_first_join() {
        let wire = wire(8);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = GroupTxStage::of(&stage_placed.core);
        assert!(!stage.answers().write_join(&mut |_join| false));
        assert!(!stage.announced(), "a beacon that did not leave");
        assert!(stage.answers().write_join(&mut |join| {
            wire.borrow_mut().seen.push(join.to_vec());
            true
        }));
        assert!(stage.announced());
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"]);
    }

    /// The pump's beacon is the stage's JOIN: three messages sent before a step leave behind the
    /// stage's first JOIN and before the step's, which advertises the number after them. Turned
    /// red by a pump that advertises its own numbers while a stage is attached.
    #[test]
    fn the_pumps_beacon_advertises_the_numbers_the_stage_handed_over() {
        let wire = wire(8);
        // The pump borrows a placed stage for as long as the program runs, as the group's holder
        // places it: left to the heap for the test's run.
        let stage_placed = alloc::boxed::Box::leak(alloc::boxed::Box::new(joined(
            &wire,
            &SessionLimits::defaults(),
        )));
        let stage = GroupTxStage::of(&stage_placed.core);
        let mut link = stage_placed.link();
        for payload in PAYLOADS {
            assert_eq!(push_put(&stage, payload), PushOutcome::Pushed);
        }
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut nothing = || None;
        let mut pump = MulticastPump::over_shared(
            TableRef::of(&mut dispatcher),
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut link,
            stage.answers(),
        );
        assert!(pump.step(&mut quiet, &mut nothing, None).is_none());
        assert_eq!(taken(&wire), ["join", "first", "second", "third", "join"]);
        let joins: Vec<u64> = wire
            .borrow()
            .seen
            .iter()
            .filter_map(|datagram| decode_join(datagram).map(|join| join.next_sn_reliable))
            .collect();
        assert_eq!(joins, [0, 3]);
        assert_eq!(pump.tx_lost(), 0);
    }

    /// What the pump pulls from its seam while a stage is attached is sent through the stage as a
    /// reply, numbered by the stage's walk: it leaves after the step's JOIN, which advertised the
    /// number before it, and the stage advertises the number past it. Turned red by a pump that
    /// drops what it pulls, or frames it with numbers of its own.
    #[test]
    fn a_reply_the_pump_pulls_is_sent_through_the_stage() {
        let wire = wire(8);
        // The pump borrows a placed stage for as long as the program runs, as the group's holder
        // places it: left to the heap for the test's run.
        let stage_placed = alloc::boxed::Box::leak(alloc::boxed::Box::new(joined(
            &wire,
            &SessionLimits::defaults(),
        )));
        let stage = GroupTxStage::of(&stage_placed.core);
        let mut link = stage_placed.link();
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pulled = Some(put("first"));
        let mut seam = || pulled.take();
        let mut pump = MulticastPump::over_shared(
            TableRef::of(&mut dispatcher),
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut link,
            stage.answers(),
        );
        assert!(pump.step(&mut quiet, &mut seam, None).is_none());
        assert_eq!(taken(&wire), ["join", "first"]);
        assert_eq!(advertised(&stage), 1);
        assert_eq!(stage.dropped(), 0);
    }

    /// A declaration that answers a member's interest is written from its parts, and leaves the
    /// socket as the datagram its owned `Declare` would. Turned red by a stage whose writer of a
    /// declaration reply writes another message, or frames it otherwise, than its owned record.
    #[cfg(any(feature = "liveliness-token", feature = "client-subscriber"))]
    #[test]
    fn a_declaration_reply_leaves_as_its_owned_declare_would() {
        use wz_session_core::multicast_reply_sink::MulticastReply;
        use wz_session_core::multicast_tx::DeclarationReply;
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core::owned_send::OwnedSend;

        let reply = DeclarationReply::Final { interest_id: 3 };
        let owned = reply.owned().expect("a final has its owned Declare");
        let lent_wire = wire(8);
        let lent_placed = joined(&lent_wire, &SessionLimits::defaults());
        let lent = GroupTxStage::of(&lent_placed.core);
        lent.enqueue_reply(MulticastReply::Declaration(reply));
        let owned_wire = wire(8);
        let by_owned_placed = joined(&owned_wire, &SessionLimits::defaults());
        let by_owned = GroupTxStage::of(&by_owned_placed.core);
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
    /// drops it once it has its number, which is the transport's drop, counted once there and not
    /// again among the drops before a number. Turned red by a reply that waits on the host, a drop
    /// the transport does not count, or one counted twice.
    #[cfg(not(feature = "multicast-send-hold"))]
    #[test]
    fn a_reply_the_socket_has_no_room_for_is_the_transports_drop() {
        let wire = wire(2);
        let stage_placed = joined(&wire, &SessionLimits::defaults());
        let stage = GroupTxStage::of(&stage_placed.core);
        stage.enqueue(put("first"));
        stage.enqueue(put("second"));
        assert_eq!(taken(&wire), ["join", "first"]);
        assert_eq!(wire.borrow().room, 0, "no wait freed room for the second");
        assert_eq!(stage.drops_total(), 0, "no drop before a number");
        #[cfg(feature = "transport-stats")]
        assert_eq!(stage.stats().report().tx.n_dropped, 1);
    }

    /// The frame the driver holds takes a reply slot: with `MAX_MULTICAST_REPLIES` stated as one,
    /// a reply while a frame is held is dropped and counted, and one after the frame left is sent.
    /// The JOIN advertises the held frame's number on its lane, and the counts tell a holder that
    /// sends nothing whether a frame is held. Turned red by a quota that does not count the held
    /// frame, a JOIN that advertises past a frame still held, or counts not told of the hold
    /// (`GroupTxCore::note_held`).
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert!(stage.holds(), "the socket refused it");
        assert!(
            stage.counts().holds(),
            "the counts tell a holder that sends nothing of the held frame"
        );
        assert_eq!(advertised(&stage), 0, "the held frame's number");
        assert!(!stage.answers().has_reply_slot());
        stage.enqueue(put("second"));
        assert_eq!(stage.dropped(), 1);
        wire.borrow_mut().room = 2;
        assert!(!stage.answers().offer_held(), "taken");
        assert!(!stage.counts().holds(), "and of the frame taken");
        assert_eq!(advertised(&stage), 1);
        stage.enqueue(put("third"));
        assert_eq!(stage.dropped(), 1);
        assert_eq!(taken(&wire), ["join", "first", "third"]);
    }

    /// A group is left as its holder lets its row go: the transmit state first, whose driver, and
    /// the pace it holds, go with it, so nothing reaches the transport after; then the transport,
    /// which frees the stack's table, and the group is joined again on the same table. Turned red by
    /// a driver that outlives its transmit state (something else holds it), or a transport the
    /// leave does not free (the rejoin would find the table held).
    #[test]
    fn a_left_group_frees_its_place_and_its_driver_goes_first() {
        let wire = wire(8);
        let old = joined(&wire, &SessionLimits::defaults());
        assert_eq!(
            push_put(&GroupTxStage::of(&old.core), "first"),
            PushOutcome::Pushed
        );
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(push_put(&stage, "third"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first", "join", "third"]);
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        let long = "x".repeat(4 * usize::from(BUDGET));
        let _ = push_put(&stage, &long);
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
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
        let stage = GroupTxStage::of(&stage_placed.core);
        stage.batch_start();
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert_eq!(push_put(&stage, "second"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join"], "the stage's first JOIN alone");
        stage.batch_flush();
        assert_eq!(
            taken(&wire),
            ["join", "second"],
            "one frame, ending in the second"
        );
        assert_eq!(advertised(&stage), 1, "one number for the frame");
        stage.batch_stop();
        assert_eq!(push_put(&stage, "third"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "second", "third"]);
    }

    /// A group's counts keep the width of what they count, a `u32` for each conduit's drops and the
    /// replies' and a flag for its JOIN, so the counts take the room they took before they were
    /// read by holders that send nothing. Turned red by counts held in 64-bit words
    /// (`GroupTxCounts`, `SessionRuntime::Count`).
    #[test]
    fn a_groups_counts_keep_the_width_of_what_they_count() {
        let counts = super::GroupTxCounts::<Rt>::default();
        assert!(
            core::mem::size_of_val(&counts) <= (Priority::NUM + 2) * core::mem::size_of::<u32>(),
            "a u32 for each count and a flag"
        );
        counts.count_drop(Priority::DEFAULT);
        assert_eq!(
            (counts.drops(Priority::DEFAULT), counts.drops_total()),
            (1, 1)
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
        let stage = GroupTxStage::of(&stage_placed.core);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "first"], "CONTROL: before the end");
        let link = stage_placed.link();
        assert!(link.is_open());
        link.end();
        assert!(!link.is_open(), "the ended session's link carries nothing");
        let _ = push_put(&stage, "second");
        assert_eq!(taken(&wire), ["join", "first"], "nothing after the end");
    }
}
