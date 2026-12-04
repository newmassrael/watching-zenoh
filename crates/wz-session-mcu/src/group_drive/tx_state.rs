// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's transmit state with what a group adds to it: the group's transmit state
//! (`GroupTx`, the conduits, frame numbers and walk a unicast session sends with) over the group's
//! driver, the quota its replies are admitted by, the drops it counts, and the JOIN that advertises
//! its numbers. One body in every profile: a host that steps its group itself places it where it
//! keeps the group's row and sends through it from its producers, and the group's pump holds it by
//! value over a driver its holder lends the socket to (`super::GroupTransmit`).
//!
//! A reply (what the group's dispatch answers a member's interest, query or ask with, and what a
//! pump's pull seam yields) is sent at once, with no wait, since it is answered inside the wait a
//! sender of the group waits with. It is admitted while the group holds fewer replies than
//! `MAX_MULTICAST_REPLIES`, the one a hold keeps out being the frame the driver holds; one past
//! that, or one the socket had no room for, is dropped and counted apart from the session's own
//! messages, which tells a deployment its declared limit is too small. No frame leaves ahead of
//! the group's first JOIN: the first sent takes the JOIN out at once ahead of it.

use core::mem::ManuallyDrop;
use core::sync::atomic::Ordering;

use wz_session_core::limits::{MaxMulticastRepliesHeld, SessionLimits};
use wz_session_core::link::SessionRuntime;
use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_WRITTEN_MAX_BYTES};
use wz_session_core::multicast_params::MulticastParams;
#[cfg(feature = "transport-stats")]
use wz_session_core::multicast_stats::MulticastStatsRecorder;
use wz_session_core::qos::Priority;
use wz_session_core::runtime_cell::{CountCell, FlagCell};
use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
#[cfg(feature = "transport-stats")]
use wz_session_core::stats::TransportStats;
use wz_session_core::transport_tx::{GroupTx, GroupTxLimits};
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token"
))]
use wz_session_core::transport_tx::{OutboundMessage, TxCount};
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token"
))]
use wz_session_core::tx_deadline::PushOutcome;

use super::HeldFrame;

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

/// A group's transmit state over the runtime `R` it is made in and the typed handle `D` on the
/// driver it sends through.
pub struct GroupTxCore<R: SessionRuntime, D> {
    /// The transmit half, let go of by this state's drop before the driver, whatever the order
    /// of the fields: the place it sends by may name a gate only the driver's hold keeps
    /// ([`Self::placed`]).
    pub(super) tx: ManuallyDrop<GroupTx<R>>,
    pub(super) driver: D,
    /// The group's own parameters, as its JOIN states them. A message's framing reads nothing of
    /// the batch, which the transport's datagram may cut (`Self::new`'s `framing`).
    pub(super) params: MulticastParams,
    /// The most replies the group holds (`MAX_MULTICAST_REPLIES`), as the creator of its session
    /// resolved it.
    quota: MaxMulticastRepliesHeld,
    /// What the state counts and tells of itself, read by holders that do not send through it.
    counts: GroupTxCounts<R>,
}

impl<R: SessionRuntime, D> Drop for GroupTxCore<R, D> {
    fn drop(&mut self) {
        // SAFETY: the transmit half is let go of here once, and nothing reads it after: the
        // driver, which may keep the gate its place names (`Self::placed`), goes after it.
        unsafe { ManuallyDrop::drop(&mut self.tx) }
    }
}

/// What a group's transmit state counts and tells of itself in counts and a flag of its runtime's
/// kind (`SessionRuntime::Count`, `SessionRuntime::Flag`), each at the width it holds: the one
/// sender of the moment writes them, and a holder that sends nothing reads them with no hold of
/// the send path, which threads that share the session can do only where they are atomics.
pub struct GroupTxCounts<R: SessionRuntime> {
    /// How many messages of the session each conduit dropped for want of room.
    drops: [R::Count; Priority::NUM],
    /// How many replies were dropped for want of a slot or of room.
    dropped: R::Count,
    /// Whether a JOIN of the group left through this state, ahead of which no frame of it leaves.
    announced: R::Flag,
    /// Whether the driver holds a frame the socket refused, as the state's last send left it.
    #[cfg(feature = "multicast-send-hold")]
    held: R::Flag,
}

impl<R: SessionRuntime> Default for GroupTxCounts<R> {
    fn default() -> Self {
        Self {
            drops: core::array::from_fn(|_| R::Count::new(0)),
            dropped: R::Count::new(0),
            announced: R::Flag::new(false),
            #[cfg(feature = "multicast-send-hold")]
            held: R::Flag::new(false),
        }
    }
}

impl<R: SessionRuntime> GroupTxCounts<R> {
    /// What `count` holds.
    fn count(count: &R::Count) -> u32 {
        count.load(Ordering::Relaxed)
    }

    /// How many messages of `priority` the session put on the group were dropped for want of
    /// room within their wait.
    pub fn drops(&self, priority: Priority) -> u32 {
        self.drops
            .get(usize::from(priority.wire_byte()))
            .map_or(0, Self::count)
    }

    /// How many replies were dropped for want of a slot or of room.
    pub fn dropped(&self) -> u32 {
        Self::count(&self.dropped)
    }

    /// Every message the group dropped before it took a frame number: the session's own of every
    /// conduit and the replies.
    pub fn drops_total(&self) -> u32 {
        self.drops
            .iter()
            .map(Self::count)
            .fold(self.dropped(), u32::saturating_add)
    }

    /// Whether a JOIN of the group left ([`GroupTxCore::announced`]).
    pub fn announced(&self) -> bool {
        self.announced.load(Ordering::Acquire)
    }

    /// One message of the session dropped on `conduit`.
    pub fn count_drop(&self, conduit: Priority) {
        if let Some(drops) = self.drops.get(usize::from(conduit.wire_byte())) {
            drops.add_one(Ordering::Relaxed);
        }
    }

    /// One reply dropped.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    fn count_reply_drop(&self) {
        self.dropped.add_one(Ordering::Relaxed);
    }

    /// A JOIN of the group left.
    fn tell_announced(&self) {
        self.announced.store(true, Ordering::Release);
    }

    /// Whether the driver held a frame the socket refused as the state's last send left it: what a
    /// holder that sends nothing reads to offer the frame again within a tick. A build without
    /// `multicast-send-hold` holds none.
    pub fn holds(&self) -> bool {
        #[cfg(feature = "multicast-send-hold")]
        {
            self.held.load(Ordering::Acquire)
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            false
        }
    }
}

impl<R: SessionRuntime, D: HeldFrame> GroupTxCore<R, D> {
    /// The state of the group `params` describes, sending through `sink`, the driver `driver` is
    /// a typed handle on: its conduits numbered from 0, its frames cut by the frame budget of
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
        Self::of(
            GroupTx::new(sink, 0, Self::tx_limits(framing)),
            driver,
            params,
            limits,
        )
    }

    /// [`Self::new`] over a link its holder placed already: `place`, the handle the state's
    /// transmit half keeps on the link, and `driver`, the typed handle the state reads the driver
    /// by, which keeps the link where its holder keeps it there (`TypedHold`): it goes after the
    /// transmit half, which this state's drop lets go of first.
    ///
    /// # Safety
    ///
    /// `driver` keeps the gate `place` names where it lies until `driver` is dropped, as the
    /// typed hold `wz_runtime_coop::owned_session::place_held` answers beside its place does: the
    /// place counts nothing, and the state reads it until its transmit half goes.
    pub unsafe fn placed(
        place: R::LinkPlace,
        driver: D,
        params: &MulticastParams,
        framing: &MulticastParams,
        limits: &SessionLimits,
    ) -> Self {
        Self::of(
            GroupTx::placed(place, 0, Self::tx_limits(framing)),
            driver,
            params,
            limits,
        )
    }

    /// The limits the group's transmit half is framed by: `framing`'s, a message behind a held
    /// conduit dropped at once whatever the profile, as a sender of the group may share the host's
    /// one thread with the holder, which is below it and cannot let go while it waits.
    fn tx_limits(framing: &MulticastParams) -> GroupTxLimits {
        GroupTxLimits {
            tx_queue: TxQueueConf {
                held_drop: HeldDrop::DropAtOnce,
                ..framing.tx_queue
            },
            ..GroupTxLimits::of_group(framing)
        }
    }

    /// The state over `tx`, its transmit half, and `driver`.
    fn of(tx: GroupTx<R>, driver: D, params: &MulticastParams, limits: &SessionLimits) -> Self {
        Self {
            tx: ManuallyDrop::new(tx),
            driver,
            params: params.clone(),
            quota: limits.max_multicast_replies_held(),
            counts: GroupTxCounts::default(),
        }
    }

    /// Start every conduit of the group at `initial_sn`, the origin stated for the group's link,
    /// so its first JOIN states it (`GroupTx::start_at`). Called before the group's first beacon
    /// and its first send.
    pub fn start_at(&self, initial_sn: u64) {
        self.tx.start_at(initial_sn);
    }

    /// What the state counts and tells of itself, which a holder that sends nothing reads.
    pub fn counts(&self) -> &GroupTxCounts<R> {
        &self.counts
    }

    /// The typed handle on the driver the state sends through.
    pub fn driver(&self) -> &D {
        &self.driver
    }

    /// Whether a sender holds one of the group's conduits now. A reply the group's own dispatch
    /// answered meanwhile on the same task would take a conduit a second time, so the holder of
    /// the group's session reads no input while this answers `true`.
    #[cfg(feature = "codec-push")]
    pub fn sending(&self) -> bool {
        self.tx.sending()
    }

    /// How many messages of `priority` the session put on the group were dropped for want of
    /// room within their wait.
    pub fn drops(&self, priority: Priority) -> u32 {
        self.counts.drops(priority)
    }

    /// Every message the group dropped before it took a frame number: the session's own of every
    /// conduit and the replies. A frame the driver dropped once it had its number is the
    /// transport's drop, counted once, where the walk's emit is told so (`transport-stats`).
    pub fn drops_total(&self) -> u32 {
        self.counts.drops_total()
    }

    /// Open the batch window (zenoh-pico `zp_batch_start` on a multicast transport).
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&self) {
        self.tx.batch_start();
    }

    /// Close the batch window and hand every conduit's open frame to the driver (zenoh-pico
    /// `zp_batch_stop`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        self.tx.batch_stop();
        self.note_held();
    }

    /// Tell the counts whether the driver holds a frame the socket refused, after a send that may
    /// have changed it.
    pub(super) fn note_held(&self) {
        #[cfg(feature = "multicast-send-hold")]
        self.counts
            .held
            .store(self.driver.holds(), Ordering::Release);
    }

    /// Whether a JOIN of the group left through this state: its holder's beacon, or one sent
    /// ahead of an answer or of the state's first frame. No frame of the state leaves before it,
    /// since a member drops every frame of a session whose JOIN it has not heard
    /// (`MulticastDispatcher`'s unknown peer), as zenoh-pico sends its JOIN as it opens the group
    /// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
    /// `z_result_t _z_multicast_open_peer(`), before anything else it sends there.
    pub fn announced(&self) -> bool {
        self.counts.announced()
    }

    /// Whether a frame of the state may leave now: a JOIN of the group left already, or the
    /// group's JOIN leaves at once ahead of it ([`Self::announced`]).
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub(super) fn lead(&self) -> bool {
        self.counts.announced() || self.join_at_once()
    }

    /// The group's JOIN offered to the socket now, with no wait and held nowhere: whether it left.
    /// What a holder sends ahead of its answers to a member, as zenoh-pico pushes a JOIN before it
    /// answers a member's interest (`vendor/zenoh-pico/src/session/interest.c` @
    /// `// Push a join in case it's a new node`): a member that has not admitted the session yet
    /// admits it from the JOIN, and so takes the answers behind it. One that did not leave is the
    /// holder's to owe its next step.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn join_at_once(&self) -> bool {
        // A socket that still refuses a frame the driver holds has no room for the JOIN either.
        if self.offer_held() {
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

    /// One network message of `count`'s class sent, counted on the band of the conduit `conduit`
    /// its frame rode.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub(super) fn count_sent(&self, conduit: Priority, count: &TxCount) {
        #[cfg(feature = "transport-stats")]
        self.tx.stats().network_message_sent(conduit, count);
        #[cfg(not(feature = "transport-stats"))]
        let _ = (conduit, count);
    }

    /// One message of the session dropped on `conduit`. Counted by the stage the host's producers
    /// push onto (`stage`), and built where it is.
    #[cfg(all(
        feature = "alloc",
        not(feature = "session-slot"),
        feature = "codec-push"
    ))]
    pub(super) fn count_drop(&self, conduit: Priority) {
        self.counts.count_drop(conduit);
    }

    /// Whether a reply is admitted now: the replies the group holds, the frame the driver holds
    /// among them, and this one, within the quota.
    fn reply_slot(&self) -> bool {
        self.quota
            .get()
            .admits(usize::from(self.holds()).saturating_add(1))
    }

    /// Send `message`, a reply whose body `body` writes, at once: counted as `count` says once
    /// sent, and in the replies' drops when the quota or the socket refused it. A reply its codec
    /// refuses is neither.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    fn admit_reply_body(
        &self,
        message: wz_session_core::transport_tx::Outbound,
        body: &dyn wz_session_core::tx_buf::WireWrite,
        count: TxCount,
    ) {
        if !self.reply_slot() || !self.lead() {
            self.counts.count_reply_drop();
            return;
        }
        let conduit = self.tx.conduit_of(message.conduit.priority);
        match self.tx.send_at_once(message, body) {
            Ok(PushOutcome::Pushed) => self.count_sent(conduit, &count),
            Ok(PushOutcome::Congested | PushOutcome::Held) => {
                self.counts.count_reply_drop();
            }
            Ok(PushOutcome::Refused(_)) | Err(_) => {}
        }
        self.note_held();
    }
}

impl<R: SessionRuntime, D: HeldFrame> GroupTxCore<R, D> {
    /// Offer the frame the driver holds to the socket again, without waiting: whether it is still
    /// refused. A build without `multicast-send-hold` holds none, and so offers none.
    pub fn offer_held(&self) -> bool {
        #[cfg(feature = "multicast-send-hold")]
        {
            let refused = self.driver.offer_held();
            self.note_held();
            refused
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            false
        }
    }

    /// Whether the driver holds a frame the socket refused. A build without
    /// `multicast-send-hold` holds none.
    pub fn holds(&self) -> bool {
        #[cfg(feature = "multicast-send-hold")]
        {
            self.driver.holds()
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            false
        }
    }

    /// How many frames a send the stack failed lost.
    pub fn lost(&self) -> u32 {
        self.driver.lost()
    }

    /// How many replies were dropped for want of a slot or of room.
    pub fn dropped(&self) -> u32 {
        self.counts.dropped()
    }

    /// Write into `on` the next number of each conduit and channel the group's JOIN states (each
    /// priority's where the group carries priorities, the default conduit's otherwise,
    /// `MulticastTxConduits::take_next`): the numbers the walk handed over, and on the lane of a
    /// frame the driver holds that frame's own, so a member told them still takes it when it
    /// leaves.
    pub fn advertised(&self, on: &mut MulticastTxConduits) {
        on.take_next(self.params.is_qos, |priority, reliable| {
            self.tx.next_sn(priority, reliable)
        });
        #[cfg(feature = "multicast-send-hold")]
        self.driver.held_lanes(&mut |lane| {
            on.set_next(
                lane.priority,
                lane.reliable,
                wz_session_core::sn::from_wire(lane.sn),
            );
        });
    }

    /// Hand `send` the group's JOIN as the state states it now: every conduit's open frame
    /// handed to the driver first, so the JOIN advertises their numbers too, and the numbers
    /// [`Self::advertised`] writes. `send` answers whether the JOIN left, and is not called where
    /// the JOIN does not encode; the first that left lets the state's frames leave behind it.
    /// Whether it left.
    pub fn write_join(&self, send: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        #[cfg(feature = "transport-batching")]
        {
            self.tx.batch_flush();
            self.note_held();
        }
        let mut written = MulticastTxConduits::new(mask_from_res(self.params.seq_num_res));
        self.advertised(&mut written);
        let mut beacon = [0u8; JOIN_WRITTEN_MAX_BYTES];
        let Some(join) = encode_join_into_slice(&self.params, &written, &mut beacon)
            .ok()
            .and_then(|len| beacon.get(..len))
        else {
            return false;
        };
        let left = send(join);
        if left {
            self.counts.tell_announced();
        }
        left
    }

    /// Whether a reply would be admitted now.
    pub fn has_reply_slot(&self) -> bool {
        self.reply_slot()
    }

    /// Send `message`, a reply lent for the call, at once: admitted by the quota, or dropped and
    /// counted.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn admit_reply(&self, message: &OutboundMessage<'_>) {
        self.admit_reply_body(message.outbound, message.body, message.count);
    }

    /// Hand every conduit's open frame to the driver, keeping the batch window open (zenoh-pico
    /// `zp_batch_flush`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush(&self) {
        self.tx.batch_flush();
        self.note_held();
    }

    /// The counters the group's sends are counted into, which its receives are counted into too.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &TransportStats {
        self.tx.stats()
    }
}
