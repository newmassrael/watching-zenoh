// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group's send socket as the driver of the one link its transmit state sends on
//! (`wz_session_core::transport_tx::GroupTx`): the walk a unicast session writes with lends a
//! slot of it, encodes a frame into the slot and hands the slot over, and the driver offers the
//! frame to the socket from where it was encoded, as zenoh-pico's multicast send writes its
//! buffer to the socket (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `static z_result_t _z_transport_tx_send_n_msg_inner(`).
//!
//! What a socket with no room makes of a frame is the build's (`multicast-send-hold`) and, in a
//! build with it, the session's policy of the same name, which its holder tells the driver
//! ([`GroupLinkDriver::with_send_hold`]; a driver told nothing holds). Without the hold the send
//! waits on the socket until it takes the frame, as zenoh-pico's blocking socket does, and holds
//! nothing. With it the frame's slot is held, the send returns, and the next ask
//! for room offers the held frames first and waits on the socket while it refuses one, as a link
//! whose queue is full answers its senders. A frame handed over with no ask while others are held
//! (a cut chain's drop marker, a window's flush) is held behind them: the walk asks no room for a
//! frame outside the bound a queue keeps, as upstream's stop batch is outside its pool.
//!
//! Either wait is the host's ([`GroupTxPace`]): its tasks run and the socket's writability is
//! waited on, so a socket that stays full is offered a frame once a wait, and never twice in a
//! row. A frame whose ask for room allowed no wait (a group's own step answers with such sends,
//! from inside the wait its senders wait with) waits in no build: refused by a full socket it is
//! a congestion drop, answered to the walk's emit, which counts it as the transport's drop where
//! every frame a link dropped is counted. The transport's own wait
//! (`GroupTransport::wait_for_room`) is not asked: a stack whose
//! socket can be full but which gives no wait of its own answers it at once, and an offer after
//! such an answer is an offer after none.
//!
//! How the driver reaches the socket is its port's ([`GroupPort`]): the sender of the transport
//! the group's holder placed beside the transmit state (`GroupSender`, the heap profile's, whose
//! senders write from any task), or the transport its holder lends it for the length of a call
//! ([`LentPort`], every profile's, whose one holder steps the group and sends from inside its
//! step). Its slots are a store of the heap (`TxRegion`) or of fixed size ([`FixedTx`]).

use core::cell::{Cell, UnsafeCell};
use core::ptr::NonNull;

use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
use wz_runtime_coop::link_storage::TxRegion;
use wz_runtime_coop::link_storage::{copied_send, TxLender, TxStore};
#[cfg(not(feature = "session-slot"))]
use wz_runtime_coop::owned_session::TypedHold;
#[cfg(not(feature = "session-slot"))]
use wz_runtime_coop::session_drive::DynSink;
use wz_runtime_coop::session_drive::SessionDatagramLink;
#[cfg(not(feature = "session-slot"))]
use wz_runtime_coop::sync::LockKind;
#[cfg(feature = "multicast-send-hold")]
use wz_session_core::inbound::{frame_lane, FrameLane};
#[cfg(feature = "alloc")]
use wz_session_core::link::RxFrame;
use wz_session_core::link::{
    BoxedLinkDriver, LinkDropCause, LinkSendOutcome, TxSlot, TxSlotGrant, SESSION_TX_SLOTS,
};
use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
#[cfg(feature = "session-slot")]
use wz_session_core::session_slot::SlotSink;

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
use super::GroupSender;
use super::GroupTxPace;

/// The slots a store of the heap lends: what a session needs of its link, and with the hold one
/// more, which the frame the socket refused keeps out.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(super) const HEAP_SLOTS: usize = if cfg!(feature = "multicast-send-hold") {
    SESSION_TX_SLOTS.saturating_add(1)
} else {
    SESSION_TX_SLOTS
};

/// The most frames the hold keeps: a lender lends no more slots than the book of a `u16` it keeps
/// them in has bits, and each held frame keeps its slot.
#[cfg(feature = "multicast-send-hold")]
const HELD_MOST: usize = u16::BITS as usize;

/// The bytes of one datagram of a store of fixed size: the most a UDP datagram carries over a
/// 1500-byte Ethernet MTU (the IPv4 and UDP headers take 28). A group framed through such a store
/// has its batch held to it, so a larger message leaves as a fragment chain.
pub const FIXED_DATAGRAM_BYTES: usize = 1500 - 20 - 8;

/// The datagrams a store of fixed size holds at once: one, the socket writing a frame before the
/// next is built, where no batch window holds a frame open beside it; a frame open on each conduit
/// and one more where the build batches (`SESSION_TX_SLOTS`); and with the hold one more, which
/// the frame the socket refused keeps out.
const FIXED_SLOTS: usize = (if cfg!(feature = "transport-batching") {
    SESSION_TX_SLOTS
} else {
    1
}) + (if cfg!(feature = "multicast-send-hold") {
    1
} else {
    0
});

/// The bytes a store of fixed size holds.
pub const FIXED_TX_BYTES: usize = FIXED_DATAGRAM_BYTES * FIXED_SLOTS;

/// A group's outbound storage of fixed size: the datagrams of [`FIXED_TX_BYTES`], cut into slots
/// of the group's batch, held to [`FIXED_DATAGRAM_BYTES`]. What a driver encodes its frames into
/// where no heap is asked for them, by value in the driver and so wherever the driver is placed.
pub struct FixedTx {
    bytes: UnsafeCell<[u8; FIXED_TX_BYTES]>,
    slot_len: usize,
}

impl FixedTx {
    /// The store of slots of `batch` bytes, held to [`FIXED_DATAGRAM_BYTES`].
    pub fn new(batch: usize) -> Self {
        Self {
            bytes: UnsafeCell::new([0; FIXED_TX_BYTES]),
            slot_len: batch.min(FIXED_DATAGRAM_BYTES),
        }
    }
}

impl TxStore for FixedTx {
    fn slots(&self) -> usize {
        FIXED_TX_BYTES.checked_div(self.slot_len).unwrap_or(0)
    }

    fn slot_len(&self) -> usize {
        self.slot_len
    }

    fn slot_base(&self, slot: usize) -> *mut u8 {
        // A pointer into the cell may be written through; the lender hands each slot to one
        // holder at a time.
        self.bytes
            .get()
            .cast::<u8>()
            .wrapping_add(slot.saturating_mul(self.slot_len))
    }
}

/// How a group's driver reaches the group's socket.
pub trait GroupPort {
    /// Offer `datagram` to the socket now: what the socket made of it, or `None` where nothing
    /// may be written now (the transport is gone, the session does not hold it open, a send on
    /// this thread has it in hand, or no holder lends it).
    fn send_now(&self, datagram: &[u8]) -> Option<GroupSend>;
}

/// The transport a holder lends for the length of a call ([`LentPort::lend`]), held as an erased
/// pointer and the two sends of its type.
#[derive(Clone, Copy)]
struct Lent {
    at: NonNull<()>,
    try_send: unsafe fn(NonNull<()>, &[u8]) -> GroupSend,
    send: unsafe fn(NonNull<()>, &[u8]),
}

/// The port of a driver whose one holder lends it the group's transport for the length of each
/// call that may send ([`Self::lend`]): a group's pump, which owns the transport, steps the group
/// and sends from inside its step. Outside a lend nothing is written. It holds no pointer that
/// outlives the call, so the driver it is part of keeps nothing of the transport's lifetime and
/// is placed wherever its transmit state is, on the heap or in a place of fixed size.
pub struct LentPort(Cell<Option<Lent>>);

impl LentPort {
    /// A port nothing is lent to.
    pub const fn new() -> Self {
        Self(Cell::new(None))
    }

    /// Run `f` with `transport` lent to the port: what `f` sends through the driver leaves on it.
    /// A lend made inside another lends for its own call, after which the outer one is back.
    pub fn lend<T: GroupTransport, U>(&self, transport: &mut T, f: impl FnOnce() -> U) -> U {
        /// Puts back what was lent before, however the call ends.
        struct Restore<'p>(&'p Cell<Option<Lent>>, Option<Lent>);

        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }

        let lent = Lent {
            at: NonNull::from(transport).cast::<()>(),
            try_send: try_send_lent::<T>,
            send: send_lent::<T>,
        };
        let _restore = Restore(&self.0, self.0.replace(Some(lent)));
        f()
    }

    /// Hand `datagram` to the lent transport's send, which waits as the stack's send does:
    /// whether a transport was lent.
    pub fn send_wait(&self, datagram: &[u8]) -> bool {
        let Some(lent) = self.0.get() else {
            return false;
        };
        // SAFETY: a transport is lent only inside `lend`, whose exclusive borrow of it lasts the
        // call, and nothing else reaches it while it is lent.
        unsafe { (lent.send)(lent.at, datagram) };
        true
    }
}

impl Default for LentPort {
    fn default() -> Self {
        Self::new()
    }
}

impl GroupPort for LentPort {
    fn send_now(&self, datagram: &[u8]) -> Option<GroupSend> {
        let lent = self.0.get()?;
        // SAFETY: as for `send_wait`.
        Some(unsafe { (lent.try_send)(lent.at, datagram) })
    }
}

/// The send of a lent transport of type `T` that answers what the socket made of the datagram.
///
/// # Safety
///
/// `at` is the transport a live `LentPort::lend` lent, of type `T`.
unsafe fn try_send_lent<T: GroupTransport>(at: NonNull<()>, datagram: &[u8]) -> GroupSend {
    // SAFETY: the caller's contract: `at` is an exclusive borrow of a `T` for the lend's length.
    unsafe { at.cast::<T>().as_mut() }.try_send_to_group(datagram)
}

/// The send of a lent transport of type `T` that waits as the stack's send does.
///
/// # Safety
///
/// As for `try_send_lent`.
unsafe fn send_lent<T: GroupTransport>(at: NonNull<()>, datagram: &[u8]) {
    // SAFETY: as for `try_send_lent`.
    unsafe { at.cast::<T>().as_mut() }.send_to_group(datagram);
}

/// A frame the socket has not taken, held in its slot until it does.
#[cfg(feature = "multicast-send-hold")]
#[derive(Clone, Copy)]
struct Held {
    slot: TxSlot,
    start: usize,
    len: usize,
}

/// What a group's step and its JOIN read of the driver its sends leave by, past the walk: the
/// frames a full socket has not taken, which the step offers again before anything else of the
/// group and whose numbers the JOIN advertises in place of the next, and the frames a send the
/// stack failed lost. Without `multicast-send-hold` nothing is held, and the answers say so.
pub trait HeldFrame {
    /// Whether a frame the socket refused is held.
    fn holds(&self) -> bool;

    /// Offer the held frames to the socket again, the first first, without waiting: whether one is
    /// still refused. A frame the socket took, or lost, is let go.
    fn offer_held(&self) -> bool;

    /// How many frames a send the stack failed lost since the driver was made.
    fn lost(&self) -> u32;

    /// Offer `datagram`, a transport message no frame carries (the group's JOIN), to the socket
    /// now, without waiting and holding nothing: whether the socket took it.
    fn send_unframed(&self, datagram: &[u8]) -> bool;

    /// Hand `each` the lane of every held frame, read off its head (its priority, channel and
    /// number), from the last held to the first. The group's JOIN advertises the number of the
    /// first held frame of each lane, which is handed last, so a member told the group's numbers
    /// while the frames wait still takes them when they leave.
    #[cfg(feature = "multicast-send-hold")]
    fn held_lanes(&self, each: &mut dyn FnMut(FrameLane));
}

/// A group's socket as a link driver: the port it reaches the socket by (`L`), the host's wait
/// for the socket's room (`P`), and the slots of `S` its frames are encoded into, each a batch of
/// the group.
pub struct GroupLinkDriver<L, P, S: TxStore> {
    port: L,
    pace: P,
    tx: TxLender<S>,
    /// How many frames a send the stack failed lost.
    lost: Cell<u32>,
    /// Whether the frame handed over next may wait for the socket: what the last ask for room
    /// allowed, taken by the send. A frame handed over with no ask (a window's flush) may.
    may_wait: Cell<bool>,
    /// Whether a frame the socket refuses is held ([`Self::with_send_hold`]).
    #[cfg(feature = "multicast-send-hold")]
    holds_sends: bool,
    /// The frames the socket has not taken, in the order they were handed over: no more than the
    /// slots the driver lends, each holding one.
    #[cfg(feature = "multicast-send-hold")]
    held: core::cell::RefCell<heapless::Deque<Held, HELD_MOST>>,
}

/// The driver of a group whose face shares its transport, on the heap: what the group's stage
/// sends through (`super::GroupTxStage::joined`).
#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
pub type GroupDriver<T, P> = GroupLinkDriver<GroupSender<T>, P, TxRegion>;

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
impl<T: GroupTransport, P: GroupTxPace> GroupDriver<T, P> {
    /// The driver that sends through `link`, whose frames are at most `batch` bytes, waiting on
    /// the socket's room with `pace`.
    pub fn new(link: GroupSender<T>, pace: P, batch: usize) -> Self {
        Self::over(link, pace, TxRegion::heap(HEAP_SLOTS, batch))
    }
}

impl<L: GroupPort, P: GroupTxPace, S: TxStore> GroupLinkDriver<L, P, S> {
    /// The driver that reaches the socket by `port`, waits on its room with `pace` and encodes
    /// its frames into the slots of `store`.
    pub fn over(port: L, pace: P, store: S) -> Self {
        Self {
            port,
            pace,
            tx: TxLender::new(store),
            lost: Cell::new(0),
            may_wait: Cell::new(true),
            #[cfg(feature = "multicast-send-hold")]
            holds_sends: true,
            #[cfg(feature = "multicast-send-hold")]
            held: core::cell::RefCell::new(heapless::Deque::new()),
        }
    }

    /// The driver whose socket with no room holds the frame it refused as `holds` says: the
    /// session's `multicast-send-hold` policy, which upstream leaves off. Off, a send waits on
    /// the socket until it takes the frame, as zenoh-pico's group send does. A build without the
    /// hold holds nothing whatever it is told.
    pub fn with_send_hold(self, holds: bool) -> Self {
        #[cfg(feature = "multicast-send-hold")]
        {
            Self {
                holds_sends: holds,
                ..self
            }
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            let _ = holds;
            self
        }
    }

    /// The port the driver reaches the socket by.
    pub fn port(&self) -> &L {
        &self.port
    }

    /// Offer `frame` to the socket: whether it is done with, taken or lost, or the socket had no
    /// room. `None` where nothing may be written now.
    fn offer(&self, frame: &[u8]) -> Option<GroupSend> {
        self.port.send_now(frame)
    }

    /// The outcome the session counts of a frame the socket was offered. A failed send loses the
    /// frame and nothing else: a group's next datagram may well leave, so the link stays open
    /// and the loss is a drop, counted ([`HeldFrame::lost`]).
    fn outcome(&self, sent: Option<GroupSend>) -> LinkSendOutcome {
        match sent {
            Some(GroupSend::Sent) => LinkSendOutcome::Sent,
            Some(GroupSend::Failed) => {
                self.lost.set(self.lost.get().saturating_add(1));
                LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
            }
            Some(GroupSend::Full) | None => LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
        }
    }

    /// The bytes of the held frame `held`, where they were written.
    #[cfg(feature = "multicast-send-hold")]
    fn held_bytes(&self, held: Held) -> &[u8] {
        let (base, _) = self.tx.storage(held.slot);
        // SAFETY: a held slot was handed over by the session and is the driver's until it is
        // released when its frame leaves; `start .. start + len` was found inside it when it was
        // held.
        unsafe { core::slice::from_raw_parts(base.wrapping_add(held.start), held.len) }
    }

    /// Keep `held` behind the frames held before it: the frame is the link's, answered sent. One
    /// past what the hold keeps, which a slot the lender lent never is, gives its slot back as a
    /// drop.
    #[cfg(feature = "multicast-send-hold")]
    fn hold(&self, held: Held) -> LinkSendOutcome {
        if self.held.borrow_mut().push_back(held).is_err() {
            self.tx.release(held.slot);
            return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
        }
        LinkSendOutcome::Sent
    }

    /// Offer the held frames again, the first first, until the socket refuses one: whether one is
    /// still held. A frame the socket took, or lost, gives its slot back.
    #[cfg(feature = "multicast-send-hold")]
    fn offer_again(&self) -> bool {
        loop {
            let Some(held) = self.held.borrow().front().copied() else {
                return false;
            };
            let sent = self.offer(self.held_bytes(held));
            if sent == Some(GroupSend::Full) {
                return true;
            }
            let _ = self.outcome(sent);
            self.held.borrow_mut().pop_front();
            self.tx.release(held.slot);
        }
    }

    /// Send the frame `start .. start + len` of `slot`, waiting on a full socket until it takes
    /// it when the last ask for room allowed a wait.
    fn send_waiting(&self, slot: TxSlot, start: usize, len: usize) -> LinkSendOutcome {
        let may_wait = self.may_wait.replace(true);
        let Some(frame) = self.tx.take(slot, start, len) else {
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        };
        loop {
            match self.offer(frame) {
                // A frame whose ask allowed no wait is not waited for: its sender may be the
                // group's own step, which runs inside the wait the host would pass to. The frame
                // has its number, so its drop is the emit's to count, as the transport's.
                Some(GroupSend::Full) if !may_wait => {
                    return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
                }
                // A group whose session ended is written by nothing: the frame is lost with its
                // link, as a stage's wait answers a producer of an ended group.
                Some(GroupSend::Full) if self.pace.ended() => {
                    return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
                }
                Some(GroupSend::Full) => {
                    self.pace.pass();
                    let _ = self.pace.wait_writable(u64::MAX);
                }
                sent => return self.outcome(sent),
            }
        }
    }

    /// Send the frame `start .. start + len` of `slot`, holding it in its slot when the socket
    /// refuses it.
    #[cfg(feature = "multicast-send-hold")]
    fn send_holding(&self, slot: TxSlot, start: usize, len: usize) -> LinkSendOutcome {
        let behind = self.offer_again();
        let Some((start, end)) = self
            .tx
            .seal(slot, start, len, |_, start, end| Some((start, end)))
        else {
            self.tx.release(slot);
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        };
        let held = Held {
            slot,
            start,
            len: end.saturating_sub(start),
        };
        // A frame handed over while others are held is one the walk asked no room for (a cut
        // chain's drop marker, a window's flush): it follows them in its slot, in the order it
        // came, since dropping the marker would leave a member waiting on a chain that never ends.
        if behind {
            return self.hold(held);
        }
        // SAFETY: the session handed the slot over, so the driver alone holds it until it is
        // released, and `seal` found `start .. end` inside it.
        let frame = unsafe { self.tx.held(slot, start, end) };
        match self.offer(frame) {
            Some(GroupSend::Full) => self.hold(held),
            sent => {
                self.tx.release(slot);
                self.outcome(sent)
            }
        }
    }

    // A link whose queue is full: the held frame is offered first, and while the socket refuses
    // it the ask runs the host's tasks and waits on the socket, once, for as long as it may.
    #[cfg(feature = "multicast-send-hold")]
    fn room_behind_held(&self, wait: RoomWait) -> RoomAnswer {
        if !self.offer_again() {
            return RoomAnswer::at_once(LinkRoom::Free);
        }
        let wait_us = wait.wait_us();
        if wait_us > 0 && !self.pace.ended() {
            let started = self.pace.now_us();
            self.pace.pass();
            let room = self.pace.wait_writable(wait_us);
            if room && !self.offer_again() {
                return RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us: self.pace.now_us().saturating_sub(started).min(wait_us),
                };
            }
        }
        RoomAnswer {
            room: LinkRoom::Congested,
            waited_us: wait_us,
        }
    }
}

impl<L: GroupPort, P: GroupTxPace, S: TxStore> HeldFrame for GroupLinkDriver<L, P, S> {
    fn holds(&self) -> bool {
        #[cfg(feature = "multicast-send-hold")]
        {
            !self.held.borrow().is_empty()
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            false
        }
    }

    fn offer_held(&self) -> bool {
        #[cfg(feature = "multicast-send-hold")]
        {
            self.offer_again()
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            false
        }
    }

    fn lost(&self) -> u32 {
        self.lost.get()
    }

    fn send_unframed(&self, datagram: &[u8]) -> bool {
        self.offer(datagram) == Some(GroupSend::Sent)
    }

    #[cfg(feature = "multicast-send-hold")]
    fn held_lanes(&self, each: &mut dyn FnMut(FrameLane)) {
        for held in self.held.borrow().iter().rev() {
            if let Some(lane) = frame_lane(self.held_bytes(*held)) {
                each(lane);
            }
        }
    }
}

// The holder keeps a typed hold on the driver beside the place its group's transmit state sends
// through, on the same cell (`HoldsLink::hold`, `place_held`), and reads the driver through it.
#[cfg(not(feature = "session-slot"))]
impl<X, D, K> HeldFrame for TypedHold<X, D, K>
where
    X: HeldFrame + ?Sized + 'static,
    D: ?Sized + DynSink,
    K: LockKind,
{
    fn holds(&self) -> bool {
        (**self).holds()
    }

    fn offer_held(&self) -> bool {
        (**self).offer_held()
    }

    fn lost(&self) -> u32 {
        (**self).lost()
    }

    fn send_unframed(&self, datagram: &[u8]) -> bool {
        (**self).send_unframed(datagram)
    }

    #[cfg(feature = "multicast-send-hold")]
    fn held_lanes(&self, each: &mut dyn FnMut(FrameLane)) {
        (**self).held_lanes(each)
    }
}

// A transmit state of the fixed-memory profile reads its driver through the sink its place handed
// out (`wz_session_core::session_slot::DriverSlot`).
#[cfg(feature = "session-slot")]
impl<X: HeldFrame + BoxedLinkDriver + ?Sized + 'static> HeldFrame for SlotSink<X> {
    fn holds(&self) -> bool {
        self.driver().holds()
    }

    fn offer_held(&self) -> bool {
        self.driver().offer_held()
    }

    fn lost(&self) -> u32 {
        self.driver().lost()
    }

    fn send_unframed(&self, datagram: &[u8]) -> bool {
        self.driver().send_unframed(datagram)
    }

    #[cfg(feature = "multicast-send-hold")]
    fn held_lanes(&self, each: &mut dyn FnMut(FrameLane)) {
        self.driver().held_lanes(each)
    }
}

impl<L: GroupPort, P: GroupTxPace, S: TxStore> BoxedLinkDriver for GroupLinkDriver<L, P, S> {
    // Bytes built apart (a transport message, a frame of a build that lends no slot) are copied
    // into a slot and sent as one, so the socket has one sender.
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        copied_send(self, bytes, reliability, Priority::DEFAULT)
    }

    // The socket writes the datagram's headers itself, so a frame starts at its slot's front.
    fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
        self.tx.acquire(0)
    }

    fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
        self.tx.storage(slot)
    }

    fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        _reliability: Reliability,
        _priority: Priority,
    ) -> LinkSendOutcome {
        #[cfg(feature = "multicast-send-hold")]
        if self.holds_sends {
            return self.send_holding(slot, start, len);
        }
        self.send_waiting(slot, start, len)
    }

    fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx.release(slot);
    }

    // Without the hold there is nothing to offer before the frame is built: the room is the
    // socket's at the send, which waits there only if this ask allowed a wait.
    fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
        #[cfg(feature = "multicast-send-hold")]
        if self.holds_sends {
            return self.room_behind_held(wait);
        }
        self.may_wait.set(wait.wait_us() > 0);
        RoomAnswer::at_once(LinkRoom::Free)
    }

    // The group's session task opens and closes the transport.
    fn open_blocking(&self) {}

    fn close_blocking(&self) {}
}

// The driver is the send half of a group's link alone: what the group receives its pump reads from
// the transport, never through the driver, so as a link of the session's set it holds no input and
// its service does nothing.
impl<L: GroupPort, P: GroupTxPace, S: TxStore> SessionDatagramLink for GroupLinkDriver<L, P, S> {
    fn service(&self) {}

    // The copying receive is the heap profile's; a build with no allocator answers the lending
    // receive alone.
    #[cfg(feature = "alloc")]
    fn try_recv(&self) -> Option<RxFrame> {
        None
    }

    fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
        false
    }
}

#[cfg(all(
    test,
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "codec-push"
))]
mod tests {
    use alloc::rc::Rc;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
    use wz_session_core::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use super::super::{GroupLink, GroupLinkCell, GroupTxPace};
    use super::{GroupDriver, HeldFrame};

    /// What the socket took and was offered, how many more it takes before it is full, and what
    /// the host did while it was: a wait of the host frees one datagram's room once `fills` is
    /// spent, as a socket that drains does; a wait asked of the transport itself frees nothing,
    /// as a stack that gives no wait of its own answers at once.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
        offers: usize,
        room: usize,
        /// How many of the host's waits find the socket still full before one frees room.
        fills: usize,
        waits: usize,
        passes: usize,
        socket_waits: usize,
        ended: bool,
        /// Whether the stack fails each send.
        fail: bool,
    }

    struct Socket(Rc<RefCell<Wire>>);

    impl GroupTransport for Socket {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, datagram: &[u8]) {
            self.0.borrow_mut().seen.push(datagram.to_vec());
        }

        fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
            let mut wire = self.0.borrow_mut();
            wire.offers += 1;
            if wire.fail {
                return GroupSend::Failed;
            }
            if wire.room == 0 {
                return GroupSend::Full;
            }
            wire.room -= 1;
            wire.seen.push(datagram.to_vec());
            GroupSend::Sent
        }

        fn wait_for_room(&self, _timeout_us: u64) -> bool {
            self.0.borrow_mut().socket_waits += 1;
            true
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    /// The host the driver waits with: its passes and waits counted on the wire. It holds the
    /// group's placed transport, as the group's row does, which goes with the driver's pace, after
    /// the driver's last send.
    struct Host {
        wire: Rc<RefCell<Wire>>,
        _cell: alloc::boxed::Box<GroupLinkCell<Socket>>,
    }

    impl GroupTxPace for Host {
        fn pass(&self) {
            self.wire.borrow_mut().passes += 1;
        }

        fn now_us(&self) -> u64 {
            0
        }

        fn wait_writable(&self, _wait_us: u64) -> bool {
            let mut wire = self.wire.borrow_mut();
            wire.waits += 1;
            if wire.fills > 0 {
                wire.fills -= 1;
                return false;
            }
            wire.room += 1;
            true
        }

        fn ended(&self) -> bool {
            self.wire.borrow().ended
        }
    }

    /// A driver over a socket with `room` datagrams of room, its link opened by the session when
    /// `open`, and the socket's record.
    fn driver(room: usize, open: bool) -> (GroupDriver<Socket, Host>, Rc<RefCell<Wire>>) {
        let wire = Rc::new(RefCell::new(Wire {
            room,
            ..Wire::default()
        }));
        let cell = alloc::boxed::Box::new(GroupLinkCell::new(Socket(Rc::clone(&wire))));
        // SAFETY: the box does not move, and the host that owns it is the driver's pace, which the
        // driver lets go of with itself.
        let mut link = unsafe { GroupLink::at(core::ptr::NonNull::from(&*cell)) };
        if open {
            assert!(link.open());
        }
        let host = Host {
            wire: Rc::clone(&wire),
            _cell: cell,
        };
        (GroupDriver::new(link.sender(), host, 64), wire)
    }

    /// [`driver`] told not to hold what a full socket refuses, as a session whose
    /// `multicast-send-hold` policy is off tells it; what a build without the hold does anyway.
    fn waiting(room: usize, open: bool) -> (GroupDriver<Socket, Host>, Rc<RefCell<Wire>>) {
        let (driver, wire) = driver(room, open);
        (driver.with_send_hold(false), wire)
    }

    /// As a link of the session's set the driver is the send half alone: it hands no input and
    /// holds none, and its service puts nothing on the socket. Turned red by a driver that reads
    /// the group's datagrams, which are its pump's.
    #[test]
    fn as_a_link_the_driver_hands_no_input() {
        use wz_runtime_coop::session_drive::SessionDatagramLink;

        let (driver, wire) = driver(1, true);
        driver.service();
        assert!(driver.try_recv().is_none());
        assert!(!driver.recv_with(&mut |_| panic!("the driver lent a datagram")));
        assert!(!driver.holds_input());
        assert!(wire.borrow().seen.is_empty(), "a service sends nothing");
    }

    /// A frame handed over leaves on the socket as it was written, from the slot it was copied
    /// into. Turned red by a send that offers the socket other bytes, or none.
    #[test]
    fn a_frame_leaves_on_the_socket_as_it_was_written() {
        let (driver, wire) = driver(1, true);
        assert_eq!(
            driver.send_blocking(&[1, 2, 3], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(wire.borrow().seen, [vec![1, 2, 3]]);
        assert_eq!(
            wire.borrow().waits,
            0,
            "a socket with room is not waited on"
        );
    }

    /// A link the session does not hold open sends nothing, and the frame is a drop that leaves
    /// the link open. Turned red by a send on a link not opened, or one answered as a writer
    /// that is gone, which would close the group's gate for good.
    #[test]
    fn a_frame_on_a_link_not_open_is_a_drop() {
        let (driver, wire) = driver(1, false);
        assert_eq!(
            driver.send_blocking(&[1], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
        );
        assert!(wire.borrow().seen.is_empty());
    }

    /// A send the stack fails loses its frame, counted, holds nothing, and leaves the link open for
    /// the next frame. Turned red by a failure not counted, one counted twice, or one that closes
    /// the link or is held as a full socket's refusal is.
    #[test]
    fn a_frame_a_send_failed_is_lost_and_counted() {
        let (driver, wire) = driver(1, true);
        wire.borrow_mut().fail = true;
        assert_eq!(
            driver.send_blocking(&[1], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
        );
        assert_eq!(driver.lost(), 1);
        assert!(!driver.holds(), "a lost frame is not held");
        wire.borrow_mut().fail = false;
        assert_eq!(
            driver.send_blocking(&[2], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(wire.borrow().seen, [vec![2]]);
        assert_eq!(driver.lost(), 1);
    }

    /// Not holding, a full socket is waited on inside the send until it takes the frame, and
    /// nothing is held: each refusal is followed by one pass of the host and one wait on the
    /// socket's writability before the frame is offered again, and the transport's own wait,
    /// which answers at once here, is never what the send waits on. Turned red by a send that
    /// returns on a full socket, offers the frame twice with no wait between (a spin), or waits on
    /// the transport's wait instead of the host's (which here never frees room, so the send would
    /// not end), and in a build with the hold by a driver that holds though told not to.
    #[test]
    fn a_full_socket_is_waited_on_before_each_offer_inside_the_send() {
        let (driver, wire) = waiting(0, true);
        wire.borrow_mut().fills = 2;
        assert_eq!(
            driver.send_blocking(&[7], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        let wire = wire.borrow();
        assert_eq!(wire.seen, [vec![7]]);
        assert_eq!(wire.offers, 4, "three refusals and the offer taken");
        assert_eq!(wire.waits, 3, "one wait after each refusal");
        assert_eq!(wire.passes, 3, "one pass of the host before each wait");
        assert_eq!(
            wire.socket_waits, 0,
            "the transport's own wait is not asked"
        );
    }

    /// Not holding, a frame whose ask for room allowed no wait is not waited for: a full socket
    /// refusing it is a congestion drop answered to the walk, with no pass of the host and no wait
    /// on the socket, and the next frame, handed over with no ask, waits as before. The CONTROL is
    /// a frame whose ask allowed a wait, which waits once and leaves. Turned red by an at-once
    /// frame that passes, waits or is answered anything but a drop, or an ask whose zero wait
    /// outlives its frame.
    #[test]
    fn a_frame_asked_at_once_is_not_waited_for_on_a_full_socket() {
        use wz_session_core::link::{LinkRoom, RoomWait};
        use wz_session_core::qos::Priority;

        let (driver, wire) = waiting(0, true);
        let answer = driver.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 0 });
        assert_eq!(answer.room, LinkRoom::Free, "nothing is held to refuse it");
        assert_eq!(
            driver.send_blocking(&[7], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
        );
        assert_eq!(
            (
                wire.borrow().offers,
                wire.borrow().waits,
                wire.borrow().passes
            ),
            (1, 0, 0),
            "offered once, with no wait and no pass"
        );
        assert_eq!(driver.lost(), 0, "a refusal is not a loss");

        let _ = driver.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 });
        assert_eq!(
            driver.send_blocking(&[8], Reliability::Reliable),
            LinkSendOutcome::Sent,
            "CONTROL: a frame that may wait waits and leaves"
        );
        assert_eq!((wire.borrow().waits, wire.borrow().passes), (1, 1));

        let _ = driver.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 0 });
        assert_eq!(
            driver.send_blocking(&[9], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "a blocking message asked at once is not waited for either"
        );
        assert_eq!(
            driver.send_blocking(&[10], Reliability::Reliable),
            LinkSendOutcome::Sent,
            "a frame with no ask of its own waits"
        );
        let wire = wire.borrow();
        assert_eq!(wire.seen, [vec![8], vec![10]]);
        assert_eq!((wire.waits, wire.passes), (2, 2));
    }

    /// Not holding, a frame a full socket refuses after the group's session ended is a drop,
    /// and nothing waits for a socket nothing will drain. Turned red by a send that waits on an
    /// ended group.
    #[test]
    fn a_full_socket_of_an_ended_group_is_a_drop() {
        let (driver, wire) = waiting(0, true);
        wire.borrow_mut().ended = true;
        assert_eq!(
            driver.send_blocking(&[7], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
        );
        let wire = wire.borrow();
        assert!(wire.seen.is_empty());
        assert_eq!((wire.offers, wire.waits, wire.passes), (1, 0, 0));
    }

    /// With the hold a frame a full socket refuses is kept and the send returns; the next ask
    /// for room offers it first, waits on the host once, and is answered once the socket took it,
    /// which the frames after it then follow. Turned red by a held frame lost, sent twice, or
    /// overtaken, or by an ask that waits on the transport's own wait.
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn a_frame_a_full_socket_refused_is_held_and_offered_first() {
        use wz_session_core::link::{LinkRoom, RoomWait};
        use wz_session_core::qos::Priority;

        let (driver, wire) = driver(0, true);
        assert_eq!(
            driver.send_blocking(&[7], Reliability::Reliable),
            LinkSendOutcome::Sent,
            "the frame is the link's"
        );
        assert!(wire.borrow().seen.is_empty(), "the socket took nothing");
        let answer = driver.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 });
        assert_eq!(answer.room, LinkRoom::Free, "the wait freed the room");
        assert_eq!((wire.borrow().waits, wire.borrow().passes), (1, 1));
        assert_eq!(wire.borrow().socket_waits, 0);
        wire.borrow_mut().room = 1;
        assert_eq!(
            driver.send_blocking(&[8], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(wire.borrow().seen, [vec![7], vec![8]]);
        assert_eq!(wire.borrow().offers, 4, "each frame offered once a wait");
    }

    /// The numbers of the held frames' lanes, as the driver hands them.
    #[cfg(feature = "multicast-send-hold")]
    fn held_sns(driver: &impl HeldFrame) -> Vec<u64> {
        let mut sns = Vec::new();
        driver.held_lanes(&mut |lane| sns.push(lane.sn));
        sns
    }

    /// With the hold the frames a full socket has not taken answer their lanes off their heads
    /// while they are held, the last first, and none once they left. Turned red by a lane read off
    /// another slot's bytes, one still answered after the socket took its frame, or the first held
    /// handed before the frames behind it, which would have the JOIN advertise past it.
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn held_frames_answer_their_lanes_until_they_leave() {
        use wz_session_core::link::RoomWait;
        use wz_session_core::qos::Priority;

        let (driver, wire) = driver(0, true);
        assert!(held_sns(&driver).is_empty(), "nothing held");
        for frame in [[0x25, 0x07, 0xAA], [0x25, 0x08, 0xBB]] {
            assert_eq!(
                driver.send_blocking(&frame, Reliability::Reliable),
                LinkSendOutcome::Sent
            );
        }
        let mut lanes = Vec::new();
        driver.held_lanes(&mut |lane| lanes.push(lane));
        assert!(lanes
            .iter()
            .all(|lane| lane.priority == Priority::DEFAULT && lane.reliable));
        assert_eq!(held_sns(&driver), [8, 7], "the first held is handed last");
        wire.borrow_mut().room = 1;
        let _ = driver.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 });
        assert_eq!(
            wire.borrow().seen,
            [vec![0x25, 0x07, 0xAA], vec![0x25, 0x08, 0xBB]]
        );
        assert!(held_sns(&driver).is_empty(), "both frames left");
    }

    /// With the hold a group's step offers the held frame again without waiting, through the
    /// typed hold the holder keeps beside the place it sends through: refused, it stays held;
    /// taken, it is let go. Turned red by an offer that waits, a frame let go while refused, or a
    /// handle that answers another driver's state.
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn a_held_frame_is_offered_again_by_the_step_without_a_wait() {
        use wz_runtime_coop::link_cells::OneTask;
        use wz_runtime_coop::session_drive::HoldsLink;

        let (driver, wire) = driver(0, true);
        // SAFETY: the held link's reference goes to the typed hold beside its owner.
        let held = unsafe { <dyn BoxedLinkDriver as HoldsLink<_, OneTask>>::hold(driver) }
            .expect("the heap takes the driver");
        let gates = wz_runtime_coop::gates::new_gates().expect("the heap has room");
        // SAFETY: the place is never read.
        let (_place, handle) = unsafe {
            wz_runtime_coop::owned_session::place_held::<
                _,
                dyn BoxedLinkDriver,
                wz_runtime_coop::sync::Shared,
            >(held, &gates)
        }
        .expect("the heap takes the row's gate");
        assert_eq!(
            handle.send_blocking(&[7], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(HeldFrame::holds(&handle));
        assert!(HeldFrame::offer_held(&handle), "still refused");
        assert!(HeldFrame::holds(&handle));
        wire.borrow_mut().room = 1;
        assert!(!HeldFrame::offer_held(&handle), "taken");
        assert!(!HeldFrame::holds(&handle));
        let wire = wire.borrow();
        assert_eq!(wire.seen, [vec![7]]);
        assert_eq!(
            (wire.waits, wire.passes),
            (0, 0),
            "the step waits on nothing"
        );
    }

    /// With the hold a frame handed over with no ask while another is held (a cut chain's drop
    /// marker, a window's flush) is held behind it, not dropped, and leaves after it once the
    /// socket takes datagrams again. Turned red by a frame so handed dropped, or one that leaves
    /// ahead of the frame held before it.
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn a_frame_handed_over_while_one_is_held_follows_it() {
        let (driver, wire) = driver(0, true);
        for frame in [[7], [8]] {
            assert_eq!(
                driver.send_blocking(&frame, Reliability::Reliable),
                LinkSendOutcome::Sent
            );
        }
        assert_eq!(driver.lost(), 0);
        assert!(driver.offer_held(), "the socket still refuses the first");
        wire.borrow_mut().room = 1;
        assert!(driver.offer_held(), "the second waits for room of its own");
        assert_eq!(wire.borrow().seen, [vec![7]]);
        wire.borrow_mut().room = 1;
        assert!(!driver.offer_held(), "both taken");
        assert_eq!(wire.borrow().seen, [vec![7], vec![8]]);
    }

    /// With the hold an ask for room whose wait finds the socket still full is congested, and
    /// the held frame stays first. Turned red by an ask answered free while the frame is held.
    #[cfg(feature = "multicast-send-hold")]
    #[test]
    fn a_held_frame_a_wait_did_not_free_leaves_the_link_congested() {
        use wz_session_core::link::{LinkRoom, RoomWait};
        use wz_session_core::qos::Priority;

        let (driver, wire) = driver(0, true);
        wire.borrow_mut().fills = 1;
        assert_eq!(
            driver.send_blocking(&[7], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        let answer = driver.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 });
        assert_eq!(answer.room, LinkRoom::Congested);
        assert_eq!(answer.waited_us, 1_000, "the whole wait was spent");
        wire.borrow_mut().room = 1;
        let answer = driver.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 });
        assert_eq!(answer.room, LinkRoom::Free, "the held frame left first");
        assert_eq!(wire.borrow().seen, [vec![7]]);
    }
}

#[cfg(test)]
mod lent_tests {
    use alloc::vec;
    use alloc::vec::Vec;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::GroupTransport;
    use wz_runtime_coop::link_storage::TxStore;
    use wz_session_core::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome};
    use wz_session_core::reliability::Reliability;

    use super::super::GroupTxPace;
    use super::{
        FixedTx, GroupLinkDriver, LentPort, FIXED_DATAGRAM_BYTES, FIXED_SLOTS, FIXED_TX_BYTES,
    };

    /// What the socket took, in order.
    #[derive(Default)]
    struct Wire {
        seen: Vec<Vec<u8>>,
    }

    impl GroupTransport for Wire {
        fn open(&mut self) -> bool {
            true
        }

        fn close(&mut self) {}

        fn service(&self) {}

        fn carrier_up(&self) -> bool {
            true
        }

        fn send_to_group(&mut self, datagram: &[u8]) {
            self.seen.push(datagram.to_vec());
        }

        fn recv_with(&mut self, _f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
            false
        }
    }

    /// A host that never waits.
    struct Still;

    impl GroupTxPace for Still {
        fn pass(&self) {}

        fn now_us(&self) -> u64 {
            0
        }

        fn wait_writable(&self, _wait_us: u64) -> bool {
            false
        }

        fn ended(&self) -> bool {
            true
        }
    }

    /// A driver whose port is lent, over a store of fixed size: no heap is asked for it.
    fn driver() -> GroupLinkDriver<LentPort, Still, FixedTx> {
        GroupLinkDriver::over(LentPort::new(), Still, FixedTx::new(64))
    }

    /// A frame handed over while the transport is lent leaves on it as it was written; one handed
    /// over with nothing lent is a drop that sends nothing, before the lend and after it. Turned
    /// red by a port that keeps the transport past its lend, or one that drops a frame sent inside
    /// it.
    #[test]
    fn a_lent_port_sends_only_while_its_transport_is_lent() {
        let driver = driver();
        let mut wire = Wire::default();
        assert_eq!(
            driver.send_blocking(&[1], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "nothing lent yet"
        );
        let sent = driver.port().lend(&mut wire, || {
            driver.send_blocking(&[2, 3], Reliability::Reliable)
        });
        assert_eq!(sent, LinkSendOutcome::Sent);
        assert_eq!(
            driver.send_blocking(&[4], Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "the lend ended"
        );
        assert_eq!(wire.seen, [vec![2, 3]]);
    }

    /// A lend made inside another sends to its own transport for its call, and the outer one is
    /// lent again after it; the waiting send reaches the lent transport too and reports nothing
    /// lent outside a lend. Turned red by an inner lend that leaves the port empty, or one that
    /// sends to the outer transport.
    #[test]
    fn a_lend_inside_another_is_its_own_and_gives_the_outer_back() {
        let driver = driver();
        let (mut outer, mut inner) = (Wire::default(), Wire::default());
        driver.port().lend(&mut outer, || {
            assert!(driver.port().send_wait(&[1]));
            let sent = driver.port().lend(&mut inner, || {
                driver.send_blocking(&[2], Reliability::Reliable)
            });
            assert_eq!(sent, wz_session_core::link::LinkSendOutcome::Sent);
            assert_eq!(
                driver.send_blocking(&[3], Reliability::Reliable),
                wz_session_core::link::LinkSendOutcome::Sent
            );
        });
        assert!(!driver.port().send_wait(&[4]), "nothing lent");
        assert_eq!(outer.seen, [vec![1], vec![3]]);
        assert_eq!(inner.seen, [vec![2]]);
    }

    /// A store of fixed size cuts its bytes into slots of the group's batch, held to one datagram:
    /// a small batch is many slots, a batch past the datagram is the build's datagrams. Turned red
    /// by a slot longer than a datagram, or slots that overrun the store.
    #[test]
    fn a_fixed_store_cuts_slots_of_the_batch_held_to_a_datagram() {
        let small = FixedTx::new(64);
        assert_eq!((small.slot_len(), small.slots()), (64, FIXED_TX_BYTES / 64));
        let large = FixedTx::new(9_000);
        assert_eq!(
            (large.slot_len(), large.slots()),
            (FIXED_DATAGRAM_BYTES, FIXED_SLOTS)
        );
        let last = large.slot_base(large.slots() - 1) as usize;
        assert!(last + large.slot_len() <= large.slot_base(0) as usize + FIXED_TX_BYTES);
    }
}
