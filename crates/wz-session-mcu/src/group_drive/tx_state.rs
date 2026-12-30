// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's transmit state with what a group adds to it: the group's send place
//! (`wz_session_core::send_place`, one batch buffer, each conduit's next number and the datagram
//! the socket refused) over the group's driver, the quota its replies are admitted by, the drops it
//! counts, and the JOIN that advertises its numbers. One body in every profile: a host that steps its group itself places it where it
//! keeps the group's row and sends through it from its producers, and the group's pump holds it by
//! value over a driver its holder lends the socket to (`super::GroupTransmit`).
//!
//! A reply (what the group's dispatch answers a member's interest, query or ask with, and what a
//! pump's pull seam yields) is sent at once, with no wait, since it is answered inside the wait a
//! sender of the group waits with. It is admitted while the group holds fewer replies than
//! `MAX_MULTICAST_REPLIES`, the one a hold keeps out being the datagram the send place keeps; one past
//! that, or one the socket had no room for, is dropped and counted apart from the session's own
//! messages, which tells a deployment its declared limit is too small. No frame leaves ahead of
//! the group's first JOIN: the first sent takes the JOIN out at once ahead of it.

use core::sync::atomic::Ordering;

use wz_session_core::limits::{MaxMulticastRepliesHeld, SessionLimits};
use wz_session_core::link::SessionRuntime;
use wz_session_core::multicast_join::{encode_join_into_slice, JOIN_WRITTEN_MAX_BYTES};
use wz_session_core::multicast_params::MulticastParams;
#[cfg(feature = "transport-stats")]
use wz_session_core::multicast_stats::{GroupStats, MulticastStatsRecorder};
use wz_session_core::qos::Priority;
#[cfg(feature = "fragment-pacing")]
use wz_session_core::runtime_cell::WordCell;
use wz_session_core::runtime_cell::{CountCell, FlagCell};
#[cfg(any(
    feature = "codec-push",
    feature = "codec-response",
    feature = "codec-response-final",
    feature = "liveliness-token"
))]
use wz_session_core::send_place::{conduit_of, PlaceMessage};
use wz_session_core::send_place::{OwnBatch, PlaceOffer, PlaceWire, SendCell, SendPlace, Waited};
use wz_session_core::sn::{mask_from_res, MulticastTxConduits};
#[cfg(feature = "transport-stats")]
use wz_session_core::stats::StatDrop;
use wz_session_core::transmitted::Transmitted;
use wz_session_core::transport_tx::GroupTxLimits;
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

use super::driver::GroupBatch;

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

    /// Hold the host's sender `wait_us`, measured by the stack (`GroupTransport::hold_for`):
    /// whether it held, and how long the hold took. What a sender that waits on the socket waits
    /// out the gap of a group that paces its fragments with. The provided form holds nothing,
    /// `(false, 0)`.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, wait_us: u64) -> (bool, u64) {
        let _ = wait_us;
        (false, 0)
    }
}

/// A group's transmit state over the runtime `R` it is made in and the typed handle `D` on the
/// driver it sends through.
pub struct GroupTxCore<R: SessionRuntime, D> {
    /// The group's send place, one sender inside at a time.
    place: SendCell<R::Word, OwnBatch<GroupBatch>>,
    pub(super) driver: D,
    /// The group's own parameters, as its JOIN states them. A message's framing reads nothing of
    /// the batch, which the transport's datagram may cut (`Self::new`'s `datagram`).
    pub(super) params: MulticastParams,
    /// The most replies the group holds (`MAX_MULTICAST_REPLIES`), as the creator of its session
    /// resolved it.
    quota: MaxMulticastRepliesHeld,
    /// What the state counts and tells of itself, read by holders that do not send through it.
    counts: GroupTxCounts<R>,
    /// The counters the group's sends are counted into, which its receives are counted into too:
    /// the session's, and the group's partitions of a node's registry where one reads them.
    #[cfg(feature = "transport-stats")]
    stats: GroupStats<R>,
}

/// What became of a reply offered to the group at once (`GroupTxCore::offer_reply`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyOffer {
    /// Written to the group's send place: on the socket, or kept by the place for its next offer.
    Taken,
    /// Nothing written, for want of a reply's slot or of the socket's room, or ahead of the
    /// group's first JOIN: the same reply may be offered again.
    Refused,
    /// Its codec refused it: nothing written, and an offer of it again is refused the same.
    Unwritten,
    /// The rules the session judges what the group sends by refused it: nothing written, and an
    /// offer of it again is refused the same. Kept apart from [`Self::Unwritten`], as nothing
    /// is sent in the place of a reply the rules refuse.
    Denied,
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
    /// How many replies were not written for their own bytes, which their codec refused.
    unwritable: R::Count,
    /// Whether a JOIN of the group left through this state, ahead of which no frame of it leaves.
    announced: R::Flag,
    /// How many datagrams a send the stack failed lost.
    lost: R::Count,
    /// How many messages the datagrams the send place gave up or the stack failed held.
    #[cfg(feature = "link-loss-count")]
    lost_messages: R::Count,
    /// How many data messages were lost after a frame took them
    /// ([`Self::framed_data_lost_this_life`]).
    #[cfg(feature = "link-loss-detail")]
    framed_data_lost: R::Count,
    /// Whether a datagram of the group left in the keep-alive tick that runs: the column a link's
    /// transmit half keeps too, marked by every datagram the socket took and by a JOIN sent by the
    /// holder's own send, and read where the tick ends ([`GroupTxCore::end_keep_alive_tick`]).
    transmitted: Transmitted<R::Flag>,
    /// Whether the send place keeps a datagram the socket refused, as the state's last send left it.
    #[cfg(feature = "multicast-send-hold")]
    held: R::Flag,
    /// When the fragment the driver refused for its pacing may leave, in the host's microseconds,
    /// as the state's last send left it: `u64::MAX` while it refused none.
    #[cfg(feature = "fragment-pacing")]
    paced_due: R::Word,
}

impl<R: SessionRuntime> Default for GroupTxCounts<R> {
    fn default() -> Self {
        Self {
            drops: core::array::from_fn(|_| R::Count::new(0)),
            dropped: R::Count::new(0),
            unwritable: R::Count::new(0),
            announced: R::Flag::new(false),
            lost: R::Count::new(0),
            #[cfg(feature = "link-loss-count")]
            lost_messages: R::Count::new(0),
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost: R::Count::new(0),
            transmitted: Transmitted::default(),
            #[cfg(feature = "multicast-send-hold")]
            held: R::Flag::new(false),
            #[cfg(feature = "fragment-pacing")]
            paced_due: R::Word::new(u64::MAX),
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

    /// How many replies were not written for their own bytes, which their codec refused: each
    /// answered by the Err in its place where that Err could be written.
    pub fn unwritable_replies(&self) -> u32 {
        Self::count(&self.unwritable)
    }

    /// Every message the group dropped for want of room or of a slot: the session's own of every
    /// conduit and the replies, before a frame took them or with the datagram of their own the
    /// socket had no room for, which the send place answered congested.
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

    /// One reply dropped: one its offer refused (`GroupTxCore::admit_reply`), or one its holder
    /// could not offer, the group's send place held by another.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn count_reply_drop(&self) {
        self.dropped.add_one(Ordering::Relaxed);
    }

    /// One reply not written for its own bytes
    /// (`wz_session_core::multicast_reply_sink::Enqueued::Unwritable`).
    pub fn count_unwritable_reply(&self) {
        self.unwritable.add_one(Ordering::Relaxed);
    }

    /// A JOIN of the group left.
    fn tell_announced(&self) {
        self.announced.store(true, Ordering::Release);
    }

    /// When the fragment the driver refused for its pacing may leave, as its last holder left it.
    #[cfg(feature = "fragment-pacing")]
    fn tell_paced_due(&self, due_us: Option<u64>) {
        self.paced_due
            .store(due_us.unwrap_or(u64::MAX), Ordering::Release);
    }

    /// When the fragment the driver refused for its pacing may leave, on the host's clock in
    /// microseconds, as the state's last send left it: what a holder that sends nothing reads to
    /// offer the datagram the place keeps again at that time and not at its tick. `None` while the
    /// driver refused none.
    #[cfg(feature = "fragment-pacing")]
    pub fn paced_due_us(&self) -> Option<u64> {
        Some(self.paced_due.load(Ordering::Acquire)).filter(|&due_us| due_us != u64::MAX)
    }

    /// Whether the send place keeps a datagram the socket refused, as its last holder left it.
    fn tell_held(&self, held: bool) {
        #[cfg(feature = "multicast-send-hold")]
        self.held.store(held, Ordering::Release);
        #[cfg(not(feature = "multicast-send-hold"))]
        let _ = held;
    }

    /// How many datagrams a send the stack failed lost.
    pub fn lost(&self) -> u32 {
        Self::count(&self.lost)
    }

    /// Every message the group accepted in this join and did not put on the wire, for any cause on
    /// its own side: the ones it dropped ([`Self::drops_total`]) and every other message of a
    /// datagram the send place gave up or the stack failed, a message sent in fragments counted
    /// once. Saturating.
    #[cfg(feature = "link-loss-count")]
    pub fn messages_lost_this_life(&self) -> u32 {
        self.drops_total()
            .saturating_add(Self::count(&self.lost_messages))
    }

    /// The data messages the group lost in this join after a frame had taken them, as a link counts
    /// its own (`wz_session_core::transport_tx::LinkTx::framed_data_lost_this_life`): none of the
    /// messages it dropped ([`Self::drops_total`]), and no control message.
    #[cfg(feature = "link-loss-detail")]
    pub fn framed_data_lost_this_life(&self) -> u32 {
        Self::count(&self.framed_data_lost)
    }

    /// Whether the send place kept a datagram the socket refused as the state's last send left it:
    /// what a holder that sends nothing reads to offer the datagram again within a tick. A build without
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

impl<R: SessionRuntime, D: PlaceWire> GroupTxCore<R, D> {
    /// The state of the group `params` describes, sending through `driver`, its batch written
    /// into `batch`: its conduits numbered from 0, its frames cut to the transport's `datagram` where it
    /// carries less than the group's batch (`MulticastParams::frame_budget`) and numbered on its ring, its replies held to the
    /// `MAX_MULTICAST_REPLIES` of `limits`, and its JOIN stating `params`. A datagram the
    /// socket refuses is kept for the next write where `holds` and the build keeps one
    /// (`multicast-send-hold`), and waited on otherwise.
    // Written field by field into a place of its own, not as one struct literal: measured 12 bytes
    // less text on each MCU image (thumbv7m and thumbv7em), whose transmit state is made by value.
    pub(super) fn new(
        driver: D,
        batch: GroupBatch,
        holds: bool,
        params: &MulticastParams,
        datagram: u16,
        limits: &SessionLimits,
    ) -> Self {
        let holds = holds && cfg!(feature = "multicast-send-hold");
        let place = SendPlace::new(
            OwnBatch::new(batch),
            GroupTxLimits::of_group(params, datagram),
            holds,
        );
        let mut made = core::mem::MaybeUninit::<Self>::uninit();
        let to = made.as_mut_ptr();
        // SAFETY: `to` is storage for one state, each field of it written once here, whole, before
        // the state is read.
        unsafe {
            core::ptr::addr_of_mut!((*to).place).write(SendCell::new(place));
            core::ptr::addr_of_mut!((*to).driver).write(driver);
            core::ptr::addr_of_mut!((*to).params).write(params.clone());
            core::ptr::addr_of_mut!((*to).quota).write(limits.max_multicast_replies_held());
            core::ptr::addr_of_mut!((*to).counts).write(GroupTxCounts::default());
            #[cfg(feature = "transport-stats")]
            core::ptr::addr_of_mut!((*to).stats).write(GroupStats::default());
            made.assume_init()
        }
    }

    /// Run `f` on the send place and the socket as the place reaches it, where no other sender is
    /// inside the place now: `None`, and `f` not run, where one is. The counts are told after
    /// whether the place keeps a refused datagram.
    pub(super) fn with_place<U>(
        &self,
        f: impl FnOnce(&mut SendPlace<OwnBatch<GroupBatch>>, &TxWire<'_, R, D>) -> U,
    ) -> Option<U> {
        let wire = TxWire {
            wire: &self.driver,
            counts: &self.counts,
            #[cfg(feature = "transport-stats")]
            stats: &self.stats,
        };
        self.place.try_with(|place| {
            let answer = f(place, &wire);
            self.counts.tell_held(place.holds());
            // A due outlives the refusal it was set by where the place kept nothing; told then, a
            // past due would wake its holder at every step.
            #[cfg(feature = "fragment-pacing")]
            self.counts
                .tell_paced_due(self.driver.paced_due_us().filter(|_| place.holds()));
            answer
        })
    }

    /// How long a frame sent with no message's own wait to go by waits for the socket's room at
    /// most: a blocking message's, as zenoh-pico flushes its batch
    /// (`vendor/zenoh-pico/src/api/api.c` @
    /// `return _z_send_n_batch(session, Z_CONGESTION_CONTROL_BLOCK);`).
    fn flush_wait_us(&self) -> u64 {
        self.params.tx_queue.wait_before_close_us
    }

    /// Offer `datagram`, a transport message no frame carries (the group's JOIN, its Close, its
    /// KeepAlive), to the socket now, behind what the batch holds, without waiting for room for it
    /// and keeping nothing of it: whether the socket took it. Not while another sender is inside the
    /// send place. In every profile, as the keep-alive tick that sends through it is.
    // One body for the Close and the KeepAlive, each sent from a body of its own.
    #[inline(never)]
    pub fn send_unframed(&self, datagram: &[u8]) -> bool {
        self.with_place(|place, wire| place.send_unframed(wire, datagram, self.flush_wait_us()))
            .unwrap_or(false)
    }

    /// Start every conduit of the group at `initial_sn`, the origin stated for the group's link,
    /// so its first JOIN states it. Called before the group's first beacon and its first send.
    pub fn start_at(&self, initial_sn: u64) {
        let _ = self.with_place(|place, _| place.start_at(initial_sn));
    }

    /// What the state counts and tells of itself, which a holder that sends nothing reads.
    pub fn counts(&self) -> &GroupTxCounts<R> {
        &self.counts
    }

    /// The group's parameters, the one value of them a holder that keeps the state in place keeps
    /// for the join: the session it runs reads them here, as a link's session reads its own where
    /// its transmit half lies.
    pub fn params(&self) -> &MulticastParams {
        &self.params
    }

    /// The driver the state sends through.
    pub fn driver(&self) -> &D {
        &self.driver
    }

    /// Whether a sender holds one of the group's conduits now. A reply the group's own dispatch
    /// answered meanwhile on the same task would take a conduit a second time, so the holder of
    /// the group's session reads no input while this answers `true`.
    #[cfg(feature = "codec-push")]
    pub fn sending(&self) -> bool {
        self.place.busy()
    }

    /// How many messages of `priority` the session put on the group were dropped for want of
    /// room within their wait.
    pub fn drops(&self, priority: Priority) -> u32 {
        self.counts.drops(priority)
    }

    /// Every message the group dropped for want of room or of a slot: the session's own of every
    /// conduit and the replies, before a frame took them or with the datagram of their own the
    /// socket had no room for, which the send place answered congested. A datagram the send place gave up once its frames had their
    /// numbers is the transport's drop, counted once where it is given up (`transport-stats`).
    pub fn drops_total(&self) -> u32 {
        self.counts.drops_total()
    }

    /// Open the batch window (zenoh-pico `zp_batch_start` on a multicast transport).
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&self) {
        let _ = self.with_place(|place, _| place.batch_start());
    }

    /// Close the batch window and send what the batch holds (zenoh-pico `zp_batch_stop`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop(&self) {
        let _ = self.with_place(|place, wire| place.batch_stop(wire, self.flush_wait_us()));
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
    /// holder's to owe its next step. It is also the beacon of a holder whose socket the state's
    /// driver owns, so such a holder writes its JOIN by this one body and not by
    /// [`Self::write_join`], whose send is the caller's.
    pub fn join_at_once(&self) -> bool {
        let left = self.with_place(|place, wire| {
            // What the batch holds leaves ahead of the JOIN, which states the numbers past it; a
            // socket that still refuses what the place keeps has no room for the JOIN either.
            place.flush(wire, self.flush_wait_us());
            if place.holds() {
                return false;
            }
            let mut beacon = [0u8; JOIN_WRITTEN_MAX_BYTES];
            self.encode_join(place, &mut beacon)
                .is_some_and(|join| place.send_unframed(wire, join, 0))
        });
        let left = left.unwrap_or(false);
        if left {
            self.counts.tell_announced();
        }
        left
    }

    /// End the group's keep-alive tick by the rule a link's ends by (`Transmitted::end_tick`): a
    /// KeepAlive offered to the socket now, behind what the batch holds, where nothing of the group
    /// left in the tick, as zenoh-pico's group does
    /// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @ `if (ztm->_common._transmitted == false) {`).
    /// One the socket has no room for is not owed again: the next tick finds the group as quiet.
    /// Sent as the group's Close is ([`Self::send_unframed`]), one body for both: the column is
    /// read with no hold of the send place, as zenoh-pico's keep-alive task reads its flag, and a
    /// sender found inside the place sends no KeepAlive beside its own speech.
    pub fn end_keep_alive_tick(&self) {
        let _ = self.counts.transmitted.end_tick(|| {
            let _ = self.send_unframed(&[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
        });
    }

    /// A step's own sends at its due, through the stage: the group's JOIN at once where `join`
    /// ([`Self::join_at_once`]), then the end of its keep-alive tick where `end_tick`
    /// ([`Self::end_keep_alive_tick`]), whose rule reads the JOIN as speech in the tick.
    // One body for a holder that reaches the stage through a lent closure, whose vtable's two
    // entries would each inline it.
    #[inline(never)]
    pub fn own_sends(&self, join: bool, end_tick: bool) {
        if join {
            let _ = self.join_at_once();
        }
        if end_tick {
            self.end_keep_alive_tick();
        }
    }

    /// The group's JOIN, written into `beacon` from the numbers `place` states now: `None` where
    /// it does not encode.
    fn encode_join<'b>(
        &self,
        place: &SendPlace<OwnBatch<GroupBatch>>,
        beacon: &'b mut [u8; JOIN_WRITTEN_MAX_BYTES],
    ) -> Option<&'b [u8]> {
        let mut written = MulticastTxConduits::new(mask_from_res(self.params.seq_num_res));
        place.advertise(&mut written);
        let len = encode_join_into_slice(&self.params, &written, beacon).ok()?;
        beacon.get(..len)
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
        self.stats.network_message_sent(conduit, count);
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

    /// Whether a reply is admitted now: the replies the group holds, the datagram the send place
    /// keeps among them, and this one, within the quota.
    fn reply_slot(&self) -> bool {
        self.quota
            .get()
            .admits(usize::from(self.holds()).saturating_add(1))
    }

    /// Offer `message`, a reply whose body `body` writes, at once: counted as `count` says once
    /// taken, and nowhere when refused, which its caller counts or owes.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    // Out of line: each kind of reply is written by a writer of its own, and every one is offered
    // by this one body.
    #[inline(never)]
    fn offer_reply_body(
        &self,
        message: wz_session_core::transport_tx::Outbound,
        body: wz_session_core::tx_buf::WireWriter<'_>,
        count: TxCount,
    ) -> ReplyOffer {
        if !self.reply_slot() || !self.lead() {
            return ReplyOffer::Refused;
        }
        let conduit = conduit_of(self.params.is_qos, message.conduit.priority);
        let sent = self.with_place(|place, wire| {
            place.push_at_once(
                wire,
                PlaceMessage::of(&message, &self.params.tx_queue),
                body,
                &self.params.tx_queue,
            )
        });
        match sent {
            Some(Ok(PushOutcome::Pushed | PushOutcome::Lost)) => {
                self.count_sent(conduit, &count);
                ReplyOffer::Taken
            }
            Some(Ok(PushOutcome::Congested | PushOutcome::ChainExpired | PushOutcome::Held))
            | None => ReplyOffer::Refused,
            Some(Ok(PushOutcome::Refused(_)) | Err(_)) => ReplyOffer::Unwritten,
        }
    }
}

impl<R: SessionRuntime, D: PlaceWire> GroupTxCore<R, D> {
    /// What a step of the holder sends first: a frame left open outside a batch window for the
    /// messages sent after it (`GroupTxCore::push_riding`), then the datagram the send place
    /// keeps, offered to the socket again without waiting. Whether that datagram is still refused.
    /// A build without `multicast-send-hold` keeps none, and so offers none; one without
    /// `group-tx-coalesce` leaves no frame open.
    // One body for the step's offer and the Close's flush where a frame left open is sent first,
    // each a body of its own.
    #[cfg_attr(feature = "group-tx-coalesce", inline(never))]
    pub fn offer_held(&self) -> bool {
        self.with_place(|place, wire| {
            // The step after the messages is when zenoh's transmit task takes a batch nothing
            // more was written into (`io/zenoh-transport/src/common/pipeline.rs` @
            // `fn try_pull_deep(&mut self) -> Pull {`).
            if open_outside_window(place) {
                place.flush(wire, self.flush_wait_us());
            }
            #[cfg(feature = "multicast-send-hold")]
            {
                place.offer_held(wire)
            }
            #[cfg(not(feature = "multicast-send-hold"))]
            {
                false
            }
        })
        .unwrap_or_else(|| self.counts.holds())
    }

    /// Whether the send place keeps a datagram the socket refused. A build without
    /// `multicast-send-hold` keeps none.
    pub fn holds(&self) -> bool {
        self.counts.holds()
    }

    /// How many datagrams a send the stack failed lost.
    pub fn lost(&self) -> u32 {
        self.counts.lost()
    }

    /// How many replies were dropped for want of a slot or of room.
    pub fn dropped(&self) -> u32 {
        self.counts.dropped()
    }

    /// Write into `on` the next number of each conduit and channel the group's JOIN states (each
    /// priority's where the group carries priorities, the default conduit's otherwise,
    /// `MulticastTxConduits::take_next`): the numbers the place handed out, and on the lane of the
    /// frame its batch still holds that frame's own, so a member told them still takes it when it
    /// leaves. Nothing is written while a sender is inside the place.
    pub fn advertised(&self, on: &mut MulticastTxConduits) {
        let _ = self.with_place(|place, _| place.advertise(on));
    }

    /// Hand `send` the group's JOIN as the state states it now: what the batch holds sent first,
    /// so the JOIN advertises the numbers past it, and the numbers [`Self::advertised`] writes.
    /// `send` answers whether the JOIN left, and is not called where the JOIN does not encode or
    /// a sender is inside the place; the first that left lets the state's frames leave behind it.
    /// Whether it left.
    pub fn write_join(&self, send: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        let mut beacon = [0u8; JOIN_WRITTEN_MAX_BYTES];
        let len = self.with_place(|place, wire| {
            place.flush(wire, self.flush_wait_us());
            self.encode_join(place, &mut beacon).map(<[u8]>::len)
        });
        let Some(join) = len.flatten().and_then(|len| beacon.get(..len)) else {
            return false;
        };
        let left = send(join);
        if left {
            self.counts.tell_announced();
            self.counts.transmitted.mark();
        }
        left
    }

    /// Whether a reply would be admitted now.
    pub fn has_reply_slot(&self) -> bool {
        self.reply_slot()
    }

    /// The form the group's session writes its Declares in and reads an unstamped one by: its
    /// params' `declare-qos-ext`.
    pub fn declare_form(&self) -> wz_session_core::policy::DeclareQosExt {
        self.params.policy.declare_qos_ext()
    }

    /// The form the group's session writes an Err in: its params' `reply-err-key`,
    /// `reply-err-qos` and `unwritable-reply`.
    pub fn err_form(&self) -> wz_session_core::policy::ErrForm {
        wz_session_core::policy::ErrForm::of(&self.params.policy)
    }

    /// The form the group's session writes the Request of a query in: its params'
    /// `request-target`.
    pub fn query_form(&self) -> wz_session_core::policy::QueryForm {
        wz_session_core::policy::QueryForm::of(&self.params.policy)
    }

    /// Send `message`, a reply lent for the call, at once: admitted by the quota, or dropped and
    /// counted. A reply its codec refuses is neither sent nor counted.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn admit_reply(&self, message: &OutboundMessage<'_>) {
        if self.offer_reply(message) == ReplyOffer::Refused {
            self.counts.count_reply_drop();
        }
    }

    /// Offer `message`, a reply lent for the call, at once, as [`Self::admit_reply`] sends it, with
    /// a refusal counted nowhere: what a holder that owes a refused reply and offers it again
    /// sends by, so a reply that leaves at its second offer is never counted as dropped.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-token"
    ))]
    pub fn offer_reply(&self, message: &OutboundMessage<'_>) -> ReplyOffer {
        self.offer_reply_body(message.outbound, message.body, message.count)
    }

    /// Hand every conduit's open frame to the driver, keeping the batch window open (zenoh-pico
    /// `zp_batch_flush`).
    #[cfg(feature = "transport-batching")]
    pub fn batch_flush(&self) {
        let _ = self.with_place(|place, wire| place.flush(wire, self.flush_wait_us()));
    }

    /// The counters the group's sends are counted into, which its receives are counted into too.
    #[cfg(feature = "transport-stats")]
    pub fn stats(&self) -> &GroupStats<R> {
        &self.stats
    }
}

/// Whether `place` keeps a frame open with no batch window open: one a message that coalesces
/// left for the messages sent after it, which the holder's next step sends
/// (`GroupTxCore::offer_held`). A frame a window holds is the window's to send. Never in a build
/// without `group-tx-coalesce`, where no message leaves one.
pub(super) fn open_outside_window(place: &SendPlace<OwnBatch<GroupBatch>>) -> bool {
    cfg!(feature = "group-tx-coalesce") && !place.windowed() && place.open_frame().is_some()
}

/// The group's socket as its send place reaches it, counted: a datagram the socket took, one it
/// gave up, and one the stack failed, where the transmit state counts them.
pub(super) struct TxWire<'a, R: SessionRuntime, W> {
    wire: &'a W,
    counts: &'a GroupTxCounts<R>,
    #[cfg(feature = "transport-stats")]
    stats: &'a GroupStats<R>,
}

impl<R: SessionRuntime, W: PlaceWire> PlaceWire for TxWire<'_, R, W> {
    // What the group's sender handed its socket is counted as sent (`GroupTxCore::push_riding`),
    // and a datagram the stack failed is counted lost here (`Self::offer`).
    const TELLS_LOSS: bool = false;

    // No sender of a group comes back for a chain; said as the session's links say it, so the
    // group's frames and the links' are written by one body.
    const KEEPS_CHAINS: bool = !R::SENDS_END_IN_CALL;

    fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
        let offered = self.wire.offer(datagram, priority, reliable);
        #[cfg(feature = "transport-stats")]
        if offered == PlaceOffer::Sent {
            self.stats.datagram_sent(datagram.len(), 1);
        }
        match offered {
            PlaceOffer::Sent => self.counts.transmitted.mark(),
            PlaceOffer::Failed => self.counts.lost.add_one(Ordering::Relaxed),
            PlaceOffer::Full | PlaceOffer::NoRoom | PlaceOffer::Closed => {}
        }
        offered
    }

    fn wait_room(&self, wait_us: u64) -> Waited {
        self.wire.wait_room(wait_us)
    }

    fn ended(&self) -> bool {
        self.wire.ended()
    }

    #[cfg(feature = "fragment-pacing")]
    fn paced_due_us(&self) -> Option<u64> {
        self.wire.paced_due_us()
    }

    fn gave_up(&self, bytes: usize) {
        #[cfg(feature = "transport-stats")]
        self.stats
            .counters()
            .inc_tx_drop(StatDrop::Transport, 1, bytes);
        #[cfg(not(feature = "transport-stats"))]
        let _ = bytes;
    }

    #[cfg(feature = "link-loss-count")]
    fn lost_messages(
        &self,
        messages: wz_session_core::send_place::LostMessages,
        _priority: Priority,
        _reliable: bool,
    ) {
        self.counts
            .lost_messages
            .add(messages.all, Ordering::Relaxed);
        #[cfg(feature = "link-loss-detail")]
        self.counts
            .framed_data_lost
            .add(messages.framed_data, Ordering::Relaxed);
    }
}
