// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's transmission stage: the group's transmit state (`GroupTx`, the conduits,
//! frame numbers and walk a unicast session sends with) over the group's driver, with what a group
//! adds to it, the quota its replies are admitted by and the drops it counts.
//!
//! A message of the session is sent through the walk on the thread that sends it, as zenoh-pico's
//! put writes a multicast message on its caller's thread
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`):
//! its conduit locked, its frame numbered and handed to the driver, which offers it to the socket
//! from where it was encoded and waits, or holds it, as the build's `multicast-send-hold` says
//! (`super::GroupDriver`). Nothing is queued between the walk and the socket, so the group's JOIN
//! advertises the numbers the walk handed over, less the frame the driver holds. No frame leaves
//! ahead of the group's first JOIN: the first sent takes the JOIN out at once ahead of it.
//!
//! A reply (what comes in through `MulticastReplyEnqueue`: what the group's dispatch answers a
//! member's interest, query or ask with) is sent at once, with no wait, since it is answered inside
//! the wait a sender of the group waits with. It is admitted while the group holds fewer replies
//! than `MAX_MULTICAST_REPLIES`, the one a hold keeps out being the frame the driver holds; one
//! past that, or one the socket had no room for, is dropped and counted apart from the session's
//! own messages, which tells a deployment its declared limit is too small.
//!
//! The group's pump reads the stage through [`GroupTxAnswers`]: the held frame it offers again
//! first, the numbers its JOIN advertises, the reply slots its pull seam fills, and the counters
//! the group's sends and receives are counted into.

use alloc::rc::{Rc, Weak};
use core::cell::{Cell, RefCell};
use core::net::SocketAddr;

use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
use wz_runtime_coop::link_cells::{CellRc, CountKind};
use wz_session_core::frame_encode::BodyEncoder;
use wz_session_core::limits::{MaxMulticastRepliesHeld, SessionLimits};
use wz_session_core::link::{BoxedLinkDriver, SessionRuntime};
use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
use wz_session_core::multicast_params::MulticastParams;
use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;
use wz_session_core::multicast_tx::{
    multicast_tx_item_encoded, MulticastTxEncoded, MulticastTxItem, MulticastTxMeta,
    MulticastTxTally,
};
use wz_session_core::qos::Priority;
use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
use wz_session_core::transport_tx::{GroupTx, GroupTxLimits};
use wz_session_core::tx_deadline::PushOutcome;
#[cfg(feature = "transport-stats")]
use {
    wz_session_core::multicast_stats::MulticastStatsRecorder,
    wz_session_core::stats::TransportStats,
};

use super::{GroupDriver, GroupShared, HeldFrame};

/// What a group's driver waits with when the group's socket has no room for a frame: the host
/// runs its tasks, the socket is waited on, and the wait is spent on the host's clock.
pub trait GroupTxPace {
    /// One pass of the host's tasks.
    fn pass(&self);

    /// The host's clock, in microseconds.
    fn now_us(&self) -> u64;

    /// Wait at most `wait_us` for the group's socket to take another datagram: whether it will.
    /// A host whose socket cannot tell answers `true`.
    fn wait_writable(&self, wait_us: u64) -> bool;

    /// Whether the group's session ended, after which nothing drains its socket.
    fn ended(&self) -> bool;
}

/// What the group's pump reads of its stage, apart from the runtime and the driver the stage is
/// made over: the pump is one body whatever the stage's types.
pub trait GroupTxAnswers {
    /// Offer the frame the driver holds to the socket again, without waiting: whether it is still
    /// refused.
    fn offer_held(&self) -> bool;

    /// Whether the driver holds a frame the socket refused.
    fn holds(&self) -> bool;

    /// How many frames a send the stack failed lost.
    fn lost(&self) -> u32;

    /// Write into `on` the next number of each conduit and channel, what the group's JOIN
    /// advertises: the numbers the walk handed over, and on the lane of a frame the driver holds
    /// that frame's own, so a member told them still takes it when it leaves.
    fn advertised(&self, on: &mut MulticastTxConduits);

    /// Hand `send` the group's JOIN as the stage states it now: every conduit's open frame
    /// handed to the driver first, so the JOIN advertises their numbers too, and the numbers
    /// [`Self::advertised`] writes: what a holder's step beacons, and what the stage sends ahead
    /// of an answer ([`GroupTxStage::join_ahead`]) or of its first frame. `send` answers whether
    /// the JOIN left, and is not called where the JOIN does not encode; the first that left lets
    /// the stage's frames leave behind it ([`GroupTxStage::announced`]). Whether it left.
    fn write_join(&self, send: &mut dyn FnMut(&[u8]) -> bool) -> bool;

    /// Whether a reply would be admitted now.
    fn has_reply_slot(&self) -> bool;

    /// Send `message`, a reply lent for the call, at once: admitted by the quota, or dropped and
    /// counted. An owned reply is handed as one
    /// ([`multicast_tx_item_encoded`](wz_session_core::multicast_tx::multicast_tx_item_encoded)),
    /// so this table of methods reaches no encoder of an owned message.
    fn admit_reply(&self, message: &MulticastTxEncoded<'_>);

    /// Hand every conduit's open frame to the driver, keeping the batch window open.
    #[cfg(feature = "transport-batching")]
    fn batch_flush(&self);

    /// The counters the group's sends are counted into, which its receives are counted into too.
    #[cfg(feature = "transport-stats")]
    fn stats(&self) -> &TransportStats;
}

/// A group's transmission stage over the runtime `R` its transmit state is made in and the
/// typed handle `D` on the driver that state sends through. Cloned, it is the same stage: the
/// face holds one clone, the group's reply sinks others, and the pump reads it through
/// [`Self::answers`].
pub struct GroupTxStage<R: SessionRuntime, D> {
    inner: Rc<Inner<R, D>>,
}

impl<R: SessionRuntime, D> Clone for GroupTxStage<R, D> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

struct Inner<R: SessionRuntime, D> {
    tx: GroupTx<R>,
    driver: D,
    /// The group's own parameters, as its JOIN states them. A message's framing reads nothing of
    /// the batch, which the transport's datagram may cut (`GroupTxStage::new`'s `framing`).
    params: MulticastParams,
    /// The most replies the group holds (`MAX_MULTICAST_REPLIES`), as the creator of its session
    /// resolved it.
    quota: MaxMulticastRepliesHeld,
    /// How many messages of the session each conduit dropped for want of room.
    drops: [Cell<u32>; Priority::NUM],
    /// How many replies were dropped for want of a slot or of room.
    dropped: Cell<u32>,
    /// Whether a JOIN of the group left through this stage, ahead of which no frame of it leaves.
    announced: Cell<bool>,
}

impl<R: SessionRuntime, D: HeldFrame> GroupTxStage<R, D> {
    /// The stage of the group `params` describes, sending through `sink`, the driver `driver` is a
    /// typed handle on: its conduits numbered from 0, its frames cut by the frame budget of
    /// `framing` (the group's parameters cut to the transport's datagram, `params` itself where
    /// the datagram carries the group's batch) and numbered on its ring, no chain refused for its
    /// length (a member's reassembly cap is its own), its replies held to the
    /// `MAX_MULTICAST_REPLIES` of `limits`, and its JOIN stating `params`.
    pub fn new(
        sink: R::LinkSink,
        driver: D,
        params: &MulticastParams,
        framing: &MulticastParams,
        limits: &SessionLimits,
    ) -> Self {
        let tx_limits = GroupTxLimits {
            // A message behind a held conduit drops at once here, whatever the profile: a sender of
            // the group may share the host's one thread with the holder, which is below it and
            // cannot let go while it waits.
            tx_queue: TxQueueConf {
                held_drop: HeldDrop::DropAtOnce,
                ..framing.tx_queue
            },
            ..GroupTxLimits::of_group(framing)
        };
        Self {
            inner: Rc::new(Inner {
                tx: GroupTx::new(sink, 0, tx_limits),
                driver,
                params: params.clone(),
                quota: limits.max_multicast_replies_held(),
                drops: core::array::from_fn(|_| Cell::new(0)),
                dropped: Cell::new(0),
                announced: Cell::new(false),
            }),
        }
    }

    /// The stage as its pump reads it.
    pub fn answers(&self) -> Rc<dyn GroupTxAnswers>
    where
        R: 'static,
        D: 'static,
    {
        Rc::clone(&self.inner) as Rc<dyn GroupTxAnswers>
    }

    /// Send `message`, a message of the session lent for the call (its body written by its
    /// encoder where the frame is built), within the message's own wait for room: pushed, it is
    /// counted as one network message of its tally's class; congested, or dropped at once behind
    /// another sender of its conduit, it is a drop of its conduit; refused by its codec, it is
    /// answered so. A send on a group whose link the session no longer holds is lost with the link
    /// and answered pushed, as a multicast transport closes nothing on one. The stage's first
    /// message leaves behind its JOIN, sent at once ahead of it; one whose JOIN cannot leave now
    /// is a drop of its conduit, answered congested.
    pub fn push_encoded(&self, message: &MulticastTxEncoded<'_>) -> PushOutcome {
        let inner = &*self.inner;
        let meta = MulticastTxMeta::of_encoded(message, &inner.params);
        if !inner.lead() {
            inner.count_drop(meta.conduit());
            return PushOutcome::Congested;
        }
        let outcome = inner
            .tx
            .send(meta.group_message(message.size), message.body)
            .unwrap_or(PushOutcome::Pushed);
        match outcome {
            PushOutcome::Pushed => inner.count_sent(&message.tally),
            PushOutcome::Congested | PushOutcome::Held => inner.count_drop(meta.conduit()),
            PushOutcome::Refused(_) => {}
        }
        outcome
    }

    /// Whether a sender holds one of the group's conduits now. A reply the group's own dispatch
    /// answered meanwhile on the same task would take a conduit a second time, so the holder of
    /// the group's session reads no input while this answers `true`.
    pub fn sending(&self) -> bool {
        self.inner.tx.sending()
    }

    /// Whether the driver holds a frame the socket refused.
    pub fn holds(&self) -> bool {
        self.inner.driver.holds()
    }

    /// How many messages of `priority` the session put on the group were dropped for want of
    /// room within their wait.
    pub fn drops(&self, priority: Priority) -> u32 {
        self.inner
            .drops
            .get(usize::from(priority.wire_byte()))
            .map_or(0, Cell::get)
    }

    /// How many replies were dropped for want of a slot or of room on the socket.
    pub fn dropped(&self) -> u32 {
        self.inner.dropped.get()
    }

    /// Every message the group dropped before it took a frame number: the session's own of every
    /// conduit and the replies. A frame the driver dropped once it had its number is the
    /// transport's drop, counted once, where the walk's emit is told so (`transport-stats`).
    pub fn drops_total(&self) -> u32 {
        let inner = &*self.inner;
        inner
            .drops
            .iter()
            .map(Cell::get)
            .fold(inner.dropped.get(), u32::saturating_add)
    }

    /// The counters the group's sends and receives are counted into.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &TransportStats {
        self.inner.tx.stats()
    }

    /// Open the batch window (zenoh-pico `zp_batch_start` on a multicast transport).
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&self) {
        self.inner.tx.batch_start();
    }

    /// Hand every conduit's open frame to the driver and keep the window open (zenoh-pico
    /// `zp_batch_flush`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush(&self) {
        self.inner.tx.batch_flush();
    }

    /// Close the batch window and hand every conduit's open frame to the driver (zenoh-pico
    /// `zp_batch_stop`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        self.inner.tx.batch_stop();
    }

    /// Send the group's JOIN ahead of whatever is sent through the stage after it, as zenoh-pico
    /// pushes a JOIN before it answers a member's interest
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`):
    /// a member that has not admitted this session yet admits it from the JOIN, and so takes the
    /// answers behind it, which it would drop as frames of no member. Sent at once, so an answer
    /// sent at once follows it; where the socket has no room for it now, asked of the session's
    /// next step through `shared` (`GroupShared::ask_join`), which sends it once there is room.
    pub fn join_ahead<X: ?Sized>(&self, shared: &GroupShared<X>) {
        if !self.inner.join_at_once() {
            shared.ask_join();
        }
    }

    /// Whether a JOIN of the group left through this stage: its holder's beacon, or one sent
    /// ahead of an answer or of the stage's first frame. No frame of the stage leaves before it,
    /// since a member drops every frame of a session whose JOIN it has not heard
    /// (`MulticastDispatcher`'s unknown peer), as zenoh-pico sends its JOIN as it opens the group
    /// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
    /// `z_result_t _z_multicast_open_peer(`), before anything else it sends there.
    pub fn announced(&self) -> bool {
        self.inner.announced.get()
    }
}

impl<R, T, P, N> GroupTxStage<R, CellRc<GroupDriver<T, P>, N>>
where
    R: SessionRuntime<LinkSink = CellRc<dyn BoxedLinkDriver, N>>,
    T: GroupTransport + 'static,
    P: GroupTxPace + 'static,
    N: CountKind,
{
    /// The group joined over `transport`: the link its session opens and its holder keeps, and the
    /// stage of the group `params` describes over a driver that reaches the link only weakly and
    /// waits on the socket's room with what `pace` makes of that weak handle. A transport whose
    /// datagram carries less than the group's batch (a raw Ethernet frame) has the group's frames
    /// and the driver's slots cut to it, while the group's JOIN still states its batch. `None`, the
    /// transport let go of, when the heap refused the driver.
    pub fn joined(
        transport: T,
        params: &MulticastParams,
        limits: &SessionLimits,
        pace: impl FnOnce(GroupSender<T>) -> P,
    ) -> Option<(GroupLink<T>, Self)> {
        let framed = params.framed_to(transport.frame_budget());
        let framing = framed.as_ref().unwrap_or(params);
        let link = GroupLink::new(transport);
        let driver = GroupDriver::new(
            link.sender(),
            pace(link.sender()),
            usize::from(framing.batch_size),
        );
        let driver = CellRc::<_, N>::try_on_heap(driver)?;
        let stage = Self::new(driver.clone().into_sink(), driver, params, framing, limits);
        Some((link, stage))
    }
}

impl<R: SessionRuntime, D: HeldFrame> Inner<R, D> {
    /// Whether a frame of the stage may leave now: a JOIN of the group left already, or the
    /// group's JOIN leaves at once ahead of it ([`GroupTxStage::announced`]).
    fn lead(&self) -> bool {
        self.announced.get() || self.join_at_once()
    }

    /// The group's JOIN offered to the socket now, with no wait and held nowhere: whether it left.
    fn join_at_once(&self) -> bool {
        // A socket that still refuses a frame the driver holds has no room for the JOIN either.
        if self.driver.offer_held() {
            return false;
        }
        self.write_join(&mut |join| {
            let sent = self.driver.send_unframed(join);
            #[cfg(feature = "transport-stats")]
            if sent {
                self.tx.stats().datagram_sent(join.len(), 1);
            }
            sent
        })
    }

    /// One network message of `tally`'s class sent.
    fn count_sent(&self, tally: &MulticastTxTally) {
        #[cfg(feature = "transport-stats")]
        self.tx.stats().network_message_sent(tally);
        #[cfg(not(feature = "transport-stats"))]
        let _ = tally;
    }

    /// One message of the session dropped on `conduit`.
    fn count_drop(&self, conduit: Priority) {
        if let Some(drops) = self.drops.get(usize::from(conduit.wire_byte())) {
            drops.set(drops.get().saturating_add(1));
        }
    }

    /// Whether a reply is admitted now: the replies the group holds, the frame the driver holds
    /// among them, and this one, within the quota.
    fn reply_slot(&self) -> bool {
        self.quota
            .get()
            .admits(usize::from(self.driver.holds()).saturating_add(1))
    }

    /// Send a reply framed as `meta` says, whose body `body` encodes in at most `size` bytes, at
    /// once: counted as `tally` says once sent, and in the replies' drops when the quota or the
    /// socket refused it. A reply its codec refuses is neither.
    fn admit_reply_body(
        &self,
        meta: MulticastTxMeta,
        size: usize,
        body: &BodyEncoder<'_>,
        tally: MulticastTxTally,
    ) {
        if !self.reply_slot() || !self.lead() {
            self.dropped.set(self.dropped.get().saturating_add(1));
            return;
        }
        match self.tx.send_at_once(meta.group_message(size), body) {
            Ok(PushOutcome::Pushed) => self.count_sent(&tally),
            Ok(PushOutcome::Congested | PushOutcome::Held) => {
                self.dropped.set(self.dropped.get().saturating_add(1));
            }
            Ok(PushOutcome::Refused(_)) | Err(_) => {}
        }
    }
}

impl<R: SessionRuntime, D: HeldFrame> GroupTxAnswers for Inner<R, D> {
    fn offer_held(&self) -> bool {
        self.driver.offer_held()
    }

    fn holds(&self) -> bool {
        self.driver.holds()
    }

    fn lost(&self) -> u32 {
        self.driver.lost()
    }

    fn advertised(&self, on: &mut MulticastTxConduits) {
        for wire in 0..Priority::NUM {
            let priority = Priority::from_wire(wire as u8);
            for reliable in [true, false] {
                on.set_next(priority, reliable, self.tx.next_sn(priority, reliable));
            }
        }
        #[cfg(feature = "multicast-send-hold")]
        self.driver.held_lanes(&mut |lane| {
            on.set_next(
                lane.priority,
                lane.reliable,
                wz_session_core::sn::from_wire(lane.sn),
            );
        });
    }

    fn write_join(&self, send: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        #[cfg(feature = "transport-batching")]
        self.tx.batch_flush();
        let mut written = MulticastTxConduits::new(mask_from_res(self.params.seq_num_res));
        self.advertised(&mut written);
        let mut beacon = [0u8; JOIN_MAX_BYTES];
        let Some(join) = encode_join_into_slice(&self.params, &written, &mut beacon)
            .ok()
            .and_then(|len| beacon.get(..len))
        else {
            return false;
        };
        let left = send(join);
        if left {
            self.announced.set(true);
        }
        left
    }

    fn has_reply_slot(&self) -> bool {
        self.reply_slot()
    }

    fn admit_reply(&self, message: &MulticastTxEncoded<'_>) {
        self.admit_reply_body(
            MulticastTxMeta::of_encoded(message, &self.params),
            message.size,
            message.body,
            message.tally,
        );
    }

    #[cfg(feature = "transport-batching")]
    fn batch_flush(&self) {
        self.tx.batch_flush();
    }

    #[cfg(feature = "transport-stats")]
    fn stats(&self) -> &TransportStats {
        self.tx.stats()
    }
}

impl<R: SessionRuntime, D: HeldFrame> MulticastReplyEnqueue for GroupTxStage<R, D> {
    fn enqueue(&self, item: MulticastTxItem) {
        multicast_tx_item_encoded(&item, |message| self.inner.admit_reply(message));
    }

    // Written from where the reply lies into the frame: no copy of it is made on the heap.
    #[cfg(any(feature = "codec-response", feature = "liveliness-token"))]
    fn enqueue_reply(&self, reply: wz_session_core::multicast_tx::MulticastTxReply<'_>) {
        let meta = reply.meta(&self.inner.params);
        let tally = reply.tally();
        reply.with_body(|body| {
            self.inner
                .admit_reply_body(meta, reply.bytes(), body, tally)
        });
    }

    // Written from the reply's parts into the frame, as a link's writer writes one: no owned
    // record of it is built. A reply the writer refuses is not sent.
    #[cfg(feature = "codec-response")]
    fn enqueue_reply_parts(&self, parts: wz_session_core::reply_stage::ReplyParts<'_>) {
        let Ok(writer) = wz_session_core::lent_response::ResponseWriter::new(parts) else {
            return;
        };
        let Ok(size) = writer.encoded_len() else {
            return;
        };
        let meta = MulticastTxMeta::of_reply(parts.qos, &self.inner.params);
        self.inner.admit_reply_body(
            meta,
            size,
            &|sink: &mut wz_session_core::tx_buf::TxSink<'_>| writer.encode_tx(sink),
            MulticastTxTally::of_reply_parts(&parts),
        );
    }

    // Written from the borrowed reply into the frame, as the session with no allocator writes it
    // to its link: no owned `Declare` of it is built.
    #[cfg(feature = "liveliness-token")]
    fn enqueue_token_reply(&self, token_id: u64, keyexpr: &str, interest_id: u64) {
        let _ = wz_session_core::multicast_tx::multicast_tx_token_reply(
            token_id,
            keyexpr,
            interest_id,
            |message| self.inner.admit_reply(message),
        );
    }

    // Written from its parts by the writer of its kind, as a link's writer writes it. The core
    // states this method wherever it declares subscribers too, which `client-subscriber` brings
    // and every group build carries: without this body there the default would build the owned
    // `Declare` and compile its encoder a second time.
    #[cfg(any(feature = "liveliness-token", feature = "client-subscriber"))]
    fn enqueue_declaration_reply(
        &self,
        reply: wz_session_core::multicast_tx::DeclarationReply<'_>,
    ) {
        let _ = wz_session_core::multicast_tx::multicast_tx_declaration_reply(reply, |message| {
            self.inner.admit_reply(message)
        });
    }

    // Written from its two numbers, as a link's writer writes it.
    #[cfg(feature = "codec-response-final")]
    fn enqueue_response_final(
        &self,
        request_id: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        let _ = wz_session_core::multicast_tx::multicast_tx_response_final(
            request_id,
            qos,
            |message| self.inner.admit_reply(message),
        );
    }
}

/// A group's transport, shared by the group's session task and its face: the task opens it as the
/// session's link, beacons on it and lets it go, and the group's driver sends on it what the
/// group's transmit state hands over, on the thread that sends, as zenoh-pico's put writes a
/// multicast message on its caller's thread
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`).
/// The face holds it and the task holds a clone; the driver holds it only weakly
/// ([`Self::sender`]), so the face that lets its link go frees the transport, and what it holds
/// of the stack, while the group's transmit state still lives.
pub struct GroupLink<T>(Rc<LinkCell<T>>);

/// What the clones of a [`GroupLink`] share: the transport, and whether the session holds it open
/// as its link.
struct LinkCell<T> {
    transport: RefCell<T>,
    open: Cell<bool>,
}

impl<T> Clone for GroupLink<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: GroupTransport> GroupLink<T> {
    /// `transport`, to be shared: not open until the session's task opens it.
    pub fn new(transport: T) -> Self {
        Self(Rc::new(LinkCell {
            transport: RefCell::new(transport),
            open: Cell::new(false),
        }))
    }
}

impl<T> GroupLink<T> {
    /// A weak handle on the transport, which sends while a clone of this link holds it.
    pub fn sender(&self) -> GroupSender<T> {
        GroupSender(Rc::downgrade(&self.0))
    }
}

/// The side of a [`GroupLink`] a group's driver sends through: it keeps nothing of the
/// transport alive, so the transport goes with the last clone of the link.
pub struct GroupSender<T>(Weak<LinkCell<T>>);

impl<T> Clone for GroupSender<T> {
    fn clone(&self) -> Self {
        Self(Weak::clone(&self.0))
    }
}

impl<T: GroupTransport> GroupSender<T> {
    /// Offer `datagram` to the socket now: what the socket made of it, or `None` where nothing
    /// may be written now: the transport is gone, the session does not hold it open, or a send
    /// on this thread has it in hand.
    pub(super) fn send_now(&self, datagram: &[u8]) -> Option<GroupSend> {
        let cell = self.0.upgrade()?;
        if !cell.open.get() {
            return None;
        }
        let mut transport = cell.transport.try_borrow_mut().ok()?;
        let sent = transport.try_send_to_group(datagram);
        Some(sent)
    }

    /// Whether the transport is still held and the session holds it open: a group that let it go
    /// is written by nothing, so nothing waits for its socket.
    pub fn is_open(&self) -> bool {
        self.0.upgrade().is_some_and(|cell| cell.open.get())
    }
}

impl<T: GroupTransport> GroupTransport for GroupLink<T> {
    fn open(&mut self) -> bool {
        let opened = self.0.transport.borrow_mut().open();
        self.0.open.set(opened);
        opened
    }

    fn close(&mut self) {
        self.0.open.set(false);
        self.0.transport.borrow_mut().close();
    }

    fn service(&self) {
        self.0.transport.borrow().service();
    }

    fn carrier_up(&self) -> bool {
        self.0.transport.borrow().carrier_up()
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        self.0.transport.borrow_mut().send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        self.0.transport.borrow_mut().try_send_to_group(datagram)
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        self.0.transport.borrow().wait_for_room(timeout_us)
    }

    fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
        self.0.transport.borrow().room_wait()
    }

    fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
        self.0.transport.borrow().input_wait()
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        self.0.transport.borrow_mut().recv_with(f)
    }

    fn keeps_input(&self) -> bool {
        self.0.transport.borrow().keeps_input()
    }

    fn keep(&mut self) {
        self.0.transport.borrow_mut().keep();
    }

    fn lends_until_next_receive(&self) -> bool {
        self.0.transport.borrow().lends_until_next_receive()
    }

    fn give_back_rx(&mut self) -> Option<wz_session_core::byte_cells::ByteBuf> {
        self.0.transport.borrow_mut().give_back_rx()
    }

    fn frame_budget(&self) -> Option<u16> {
        self.0.transport.borrow().frame_budget()
    }
}

#[cfg(test)]
mod tests {
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::RefCell;
    use core::net::SocketAddr;

    use wz_runtime_coop::group_transport::{GroupSend, GroupTransport};
    use wz_runtime_coop::{ClockSource, CoopRuntime};
    use wz_session_core::driver_loop::IterationEvent;
    use wz_session_core::join_decode::decode_join;
    use wz_session_core::limits::SessionLimits;
    use wz_session_core::multicast_dispatch::{MulticastConfig, MulticastDispatcher};
    use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_MAX_BYTES};
    use wz_session_core::multicast_params::{GroupJoinRule, MulticastDriveConfig, MulticastParams};
    use wz_session_core::multicast_reply_sink::MulticastReplyEnqueue;
    use wz_session_core::multicast_tx::{multicast_put_literal, MulticastTxItem};
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::qos::Priority;
    use wz_session_core::session_init_params::{LinkRxConf, TxQueueConf};
    use wz_session_core::sn::{self, MulticastTxConduits};
    use wz_session_core::tx_deadline::PushOutcome;
    use wz_session_core::wire_const::T_MID_JOIN;
    use wz_session_core::WhatAmI;

    use super::super::HeldFrame;
    use super::{GroupLink, GroupSender, GroupTxPace, GroupTxStage};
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

    /// The group joined on `wire` as a holder joins it: its link, opened, which the test holds as
    /// the face does, and the stage over a driver that holds the link weakly.
    fn joined(
        wire: &Rc<RefCell<Wire>>,
        limits: &SessionLimits,
    ) -> (
        GroupTxStage<Rt, impl HeldFrame + 'static>,
        GroupLink<Socket>,
    ) {
        let socket = Socket::join(wire).expect("the stack's table is free");
        let (mut link, stage) =
            GroupTxStage::<Rt, _>::joined(socket, &params(), limits, |link| Host {
                wire: Rc::clone(wire),
                link,
            })
            .expect("the heap takes the driver");
        assert!(link.open());
        (stage, link)
    }

    fn put(payload: &str) -> MulticastTxItem {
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
        let shared = crate::group_drive::GroupShared::new(());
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

    /// A JOIN the full socket has no room for, or that a link the session no longer holds open
    /// cannot carry, is asked of the session's next step instead, and nothing leaves. The CONTROL
    /// is the same stage once the socket has room, whose JOIN leaves at once. Turned red by a
    /// JOIN that is lost when it cannot leave now, or one asked of the step as well as sent.
    #[test]
    fn a_join_ahead_that_cannot_leave_now_is_asked_of_the_step() {
        let wire = wire(0);
        let (stage, mut link) = joined(&wire, &SessionLimits::defaults());
        let shared = crate::group_drive::GroupShared::new(());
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
    /// room. Turned red by a stage that lets a frame out before its JOIN (`Inner::lead`), or one
    /// that sends a JOIN ahead of every frame.
    #[test]
    fn nothing_leaves_a_stage_ahead_of_its_first_join() {
        let shut = wire(8);
        let wire = wire(0);
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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

        let (closing, mut closed) = joined(&shut, &SessionLimits::defaults());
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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
        let (stage, mut link) = joined(&wire, &SessionLimits::defaults());
        for payload in PAYLOADS {
            assert_eq!(push_put(&stage, payload), PushOutcome::Pushed);
        }
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut nothing = || None;
        let mut pump = MulticastPump::new(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut link,
        );
        pump.attach_tx_stage(stage.answers());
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
        let (stage, mut link) = joined(&wire, &SessionLimits::defaults());
        let params = params();
        let runtime = CoopRuntime::try_new(Frozen).expect("the heap has room");
        let mut dispatcher = MulticastDispatcher::<4>::new(MulticastConfig::new(5_000));
        let mut quiet = |_event: IterationEvent<'_, '_>| {};
        let mut pulled = Some(put("first"));
        let mut seam = || pulled.take();
        let mut pump = MulticastPump::new(
            &mut dispatcher,
            MulticastDriveConfig {
                params: &params,
                tick_ms: 5,
                max_iters: None,
            },
            &SessionPolicy::defaults(),
            &runtime,
            &mut link,
        );
        pump.attach_tx_stage(stage.answers());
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
        use wz_session_core::multicast_tx::{DeclarationReply, MulticastTxReply};

        let reply = DeclarationReply::Final { interest_id: 3 };
        let owned = reply.owned().expect("a final has its owned Declare");
        let lent_wire = wire(8);
        let (lent, _lent_link) = joined(&lent_wire, &SessionLimits::defaults());
        lent.enqueue_declaration_reply(reply);
        let owned_wire = wire(8);
        let (by_owned, _owned_link) = joined(&owned_wire, &SessionLimits::defaults());
        by_owned.enqueue(MulticastTxReply::DeclareReply(&owned).to_item());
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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
    /// The JOIN advertises the held frame's number on its lane. Turned red by a quota that does
    /// not count the held frame, or a JOIN that advertises past a frame still held.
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
        let (stage, _link) = joined(&wire, &limits);
        assert_eq!(push_put(&stage, "first"), PushOutcome::Pushed);
        assert!(stage.holds(), "the socket refused it");
        assert_eq!(advertised(&stage), 0, "the held frame's number");
        assert!(!stage.answers().has_reply_slot());
        stage.enqueue(put("second"));
        assert_eq!(stage.dropped(), 1);
        wire.borrow_mut().room = 2;
        assert!(!stage.answers().offer_held(), "taken");
        assert_eq!(advertised(&stage), 1);
        stage.enqueue(put("third"));
        assert_eq!(stage.dropped(), 1);
        assert_eq!(taken(&wire), ["join", "first", "third"]);
    }

    /// The face that lets its link go frees the transport, and the stack's table with it, while
    /// the stage and its driver live on: the group is joined again on the same table, and the old
    /// stage's send reaches nothing. Turned red by a driver that holds the transport (the rejoin
    /// would find the table held).
    #[test]
    fn a_rejoin_after_a_leave_takes_the_stacks_table_again() {
        let wire = wire(8);
        let (old, link) = joined(&wire, &SessionLimits::defaults());
        assert_eq!(push_put(&old, "first"), PushOutcome::Pushed);
        assert_eq!(wire.borrow().tables, 1);
        drop(link);
        assert_eq!(wire.borrow().tables, 0, "the transport left with the link");
        wire.borrow_mut().seen.clear();
        assert_eq!(push_put(&old, "second"), PushOutcome::Pushed);
        assert!(wire.borrow().seen.is_empty(), "nothing holds a socket");
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
        assert_eq!(push_put(&stage, "third"), PushOutcome::Pushed);
        assert_eq!(taken(&wire), ["join", "third"]);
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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
        let (stage, _link) = joined(&wire, &SessionLimits::defaults());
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
}
