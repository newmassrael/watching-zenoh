// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A transport's send place in zenoh-pico's `_wbuf` form, which its unicast and multicast
//! transports share (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
//! `} _z_transport_common_t;`): one batch buffer, the next sequence number of each conduit and
//! channel, and the one datagram the link refused, held in that buffer and offered first at the
//! next write.
//!
//! A message is written once, straight into the buffer: behind a frame header numbered with the
//! next number of its conduit and channel where no frame of the same lane is open, joined to the
//! open frame where one is, and the buffer handed to the socket unless a batch window holds it
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `static z_result_t _z_transport_tx_send_n_msg_inner(`). A message the open frame has no room
//! for sends the frame and opens one of its own (@
//! `static z_result_t _z_transport_tx_batch_overflow(`), and one past the whole batch leaves as a
//! chain of fragments, each written into the same buffer and sent in turn (@
//! `static z_result_t _z_transport_tx_send_fragment_inner(`). Nothing is queued between the write
//! and the link, so the numbers a group's JOIN states are the place's own, less the frame the
//! buffer still holds.
//!
//! The link is reached through [`PlaceWire`], which its holder implements over the link and the
//! host's wait. A link with no room for the batch is waited on until it takes it, no longer than
//! the message's sender may wait, or, under the `multicast-send-hold` policy, kept in the buffer and
//! the message answered sent; while it is kept a message waits for room within its own wait, and is
//! dropped as congested past it. A link's place keeps the batch its link
//! cannot begin yet, as a stream link still writing the rest of an earlier frame cannot. The bytes the batch is written into are
//! lent by the place's [`BatchLend`], one batch at a time: a buffer the place holds itself
//! ([`OwnBatch`]), or bytes its link lends.
//!
//! The place is written through `&mut`; [`SendCell`] is what its holder keeps it in, which
//! lets one sender in at a time and answers a second that it is held, as zenoh-pico's dropping send
//! gives up on a transmit lock another send holds (@
//! `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).

use core::cell::UnsafeCell;
use core::sync::atomic::Ordering;

#[cfg(wz_data_send)]
use sce_forge_runtime::codec::CodecError;

use crate::byte_cells::CellFlag;
#[cfg(wz_data_send)]
use crate::frame_encode::{begin_frame, frame_flags};
use crate::link::{LinkRoom, RoomAnswer, RoomWait};
use crate::qos::Priority;
use crate::runtime_cell::WordCell;
#[cfg(wz_data_send)]
use crate::send_wire_error::SendWireError;
use crate::sn::{MulticastTxConduits, PlaceSn, Sn, GROUP_SN_CONDUITS};
use crate::transport_tx::GroupTxLimits;
#[cfg(wz_data_send)]
use crate::transport_tx::Outbound;
#[cfg(wz_data_send)]
use crate::tx_buf::{Layout, WireWriter};
#[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
use crate::tx_deadline::same_sender;
#[cfg(all(
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    wz_data_send
))]
use crate::tx_deadline::MANY_MESSAGES;
#[cfg(wz_data_send)]
use crate::tx_deadline::{PushDeadline, PushOutcome, SenderDeadline};
use crate::tx_ring::{Reservation, TxRing};

/// How many batches a send place holds at once, the one open or the one kept: one, as
/// zenoh-pico's transport holds one write buffer. Upstream zenoh's transmission pipeline fills a
/// queue of batches ahead of its link for each priority
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `for _ in 0..*num {`), two by default
/// (`commons/zenoh-config/src/defaults.rs` @ `impl Default for QueueSizeConf {`). The place's
/// state holds one, so this is one for every preset until it holds more.
pub const PLACE_BATCHES: usize = 1;

const _: () = assert!(PLACE_BATCHES == 1, "a send place's state holds one batch");

/// What the link made of a datagram offered to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceOffer {
    /// The link took it.
    Sent,
    /// The link has no room for it now.
    Full,
    /// The link had no room for it and let it go: given up as one the place found no room for,
    /// which waiting does not bring back.
    NoRoom,
    /// The stack failed the send: the datagram is lost, and the next may well leave.
    Failed,
    /// Nothing may be written now: the transport is gone, or its session does not hold it open.
    Closed,
}

/// Whether a place of the build may give up a datagram its link let go for want of room
/// ([`PlaceOffer::NoRoom`]): a group's send place does, and a unicast session's over a host's
/// sockets (`RouteGroup::gives_up`).
const ROOM_LET_GO: bool = cfg!(wz_room_let_go);

impl PlaceOffer {
    /// Whether the place gave the datagram up for want of room, which the push that sent it
    /// answers congested (`PlaceState::pushed`).
    #[inline(always)]
    const fn given_up(self) -> bool {
        matches!(self, Self::Full) || self.let_go_for_room()
    }

    /// Whether the place gave up a datagram its link let go for want of room ([`Self::NoRoom`]):
    /// in a build with no route that gives one up (`RouteGroup::gives_up`) this is the constant
    /// `false`.
    #[inline(always)]
    const fn let_go_for_room(self) -> bool {
        ROOM_LET_GO && matches!(self, Self::NoRoom)
    }
}

/// How long what a batch holds, answered as sent, waits for the room of its link before it is given
/// up, by whether every message of it may be dropped or one may not ([`SendPlace::flush_within`]):
/// microseconds, or none where it is kept however long that takes. The flushes one call makes spend
/// one such wait between them.
///
/// A wire that waits in its call (`PlaceWire::waits_for_room`) waits that long there. Behind any other
/// the batch stays open and its sender waits with the place let go of, so how much of the wait is
/// over is said again at each try: the batch is given up at the one that has none left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchWait {
    /// Of a batch whose every message may be dropped, in microseconds.
    may_drop_us: u64,
    /// Of a batch that holds a message that may not be dropped.
    blocks_us: u64,
    spent_us: u64,
    /// Whether a batch with none of its wait left is given up, by the same two.
    gives_up: (bool, bool),
    /// Whether its caller comes back for a batch left open, and gives it up itself.
    #[cfg(wz_place_keeps)]
    comes_back: bool,
}

impl BatchWait {
    /// Offered once and kept where there is no room.
    #[must_use]
    pub const fn keep() -> Self {
        Self {
            gives_up: (false, false),
            ..Self::up_to(0)
        }
    }

    /// Offered once and given up where there is no room.
    #[must_use]
    pub const fn give_up() -> Self {
        Self::up_to(0)
    }

    /// Waited for `wait_us` at most, whatever it holds.
    #[must_use]
    pub const fn up_to(wait_us: u64) -> Self {
        Self {
            may_drop_us: wait_us,
            blocks_us: wait_us,
            spent_us: 0,
            gives_up: (true, true),
            #[cfg(wz_place_keeps)]
            comes_back: false,
        }
    }

    /// Waited for as the messages of the session's queue `conf` are, `spent_us` of it over: up to
    /// its `wait_before_drop_us` where all it holds may be dropped, and to its
    /// `wait_before_close_us` where a message of it may not.
    #[must_use]
    pub const fn of_queue(conf: &crate::session_init_params::TxQueueConf, spent_us: u64) -> Self {
        Self {
            may_drop_us: conf.wait_before_drop_us,
            blocks_us: conf.wait_before_close_us,
            spent_us,
            gives_up: (true, true),
            #[cfg(wz_place_keeps)]
            comes_back: true,
        }
    }

    /// This wait, no longer than `at_most_us` whatever the batch holds.
    #[must_use]
    pub const fn within(self, at_most_us: u64) -> Self {
        const fn least(wait_us: u64, at_most_us: u64) -> u64 {
            if wait_us < at_most_us {
                wait_us
            } else {
                at_most_us
            }
        }
        Self {
            may_drop_us: least(self.may_drop_us, at_most_us),
            blocks_us: least(self.blocks_us, at_most_us),
            ..self
        }
    }

    /// How much of it is over.
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        wz_data_send
    ))]
    pub(crate) const fn spent_us(&self) -> u64 {
        self.spent_us
    }

    /// What is left of the wait of a batch that holds a message that may not be dropped.
    #[cfg(all(feature = "transport-batching", wz_link_parks))]
    pub(crate) const fn left_blocking_us(&self) -> u64 {
        self.blocks_us.saturating_sub(self.spent_us)
    }

    /// How a push of `deadline` waits for the batch its message is of, or for those in front of it.
    /// The room of a wire that waits in the push (`waits`) is waited for there; behind any other the
    /// push that finds none leaves the batch as it was and its sender waits with the place let go of,
    /// and the one made once that wait is spent gives it up (`PushDeadline::gives_up_batch`).
    #[cfg(all(
        feature = "transport-batching",
        feature = "transport-qos",
        wz_data_send
    ))]
    pub(crate) fn of_push(deadline: &PushDeadline, waits: bool) -> Self {
        Self {
            gives_up: (
                deadline.gives_up_batch(waits, false),
                deadline.gives_up_batch(waits, true),
            ),
            #[cfg(wz_place_keeps)]
            comes_back: true,
            ..Self::up_to(if waits { deadline.ask().wait_us() } else { 0 })
        }
    }

    /// How a batch that holds a message that may not be dropped where `blocks` is sent over a wire
    /// that waits in the call where `waits`: over any other, one with some of its wait left stays
    /// open for its sender to wait.
    fn until(&self, blocks: bool, waits: bool) -> BatchUntil {
        let (wait_us, gives_up) = if blocks {
            (self.blocks_us, self.gives_up.1)
        } else {
            (self.may_drop_us, self.gives_up.0)
        };
        let left_us = wait_us.saturating_sub(self.spent_us);
        BatchUntil {
            wait_us: if waits { left_us } else { 0 },
            gives_up: gives_up && (waits || left_us == 0),
            #[cfg(wz_place_keeps)]
            comes_back: self.comes_back && !waits,
        }
    }
}

/// What a flush made of the open batches it walked ([`SendPlace::flush_within`]), each of which comes
/// to an end of its own: some of what they held may be kept and some lost, and what is neither is the
/// flush's to send no more, having left, been given up over a wire that tells no loss of that, or been
/// held for the wire's holder to offer again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowSent(u8);

impl WindowSent {
    /// Nothing of it is kept or lost.
    pub const WHOLE: Self = Self(0);
    /// A batch of droppable messages alone; the bit after it is of one that holds another.
    const KEPT: u8 = 1;
    const LOST: u8 = 1 << 2;

    /// A batch its link had no room for, open still, that holds a message that may not be dropped where
    /// `blocks`: its sender waits for that room and flushes again.
    #[must_use]
    pub const fn kept(blocks: bool) -> Self {
        Self(Self::KEPT << blocks as u8)
    }

    /// A batch its link failed, or given up for want of room, which loses what it held.
    #[must_use]
    pub const fn lost(blocks: bool) -> Self {
        Self(Self::LOST << blocks as u8)
    }

    /// What this and `other` come to.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether some of it is kept.
    #[must_use]
    pub const fn keeps(self) -> bool {
        self.0 & (Self::KEPT | Self::KEPT << 1) != 0
    }

    /// Whether a message that may not be dropped is kept.
    #[must_use]
    pub const fn keeps_blocking(self) -> bool {
        self.0 & Self::KEPT << 1 != 0
    }

    /// Whether some of it was lost.
    #[must_use]
    pub const fn loses(self) -> bool {
        self.0 >= Self::LOST
    }

    /// This, of a sender that is told of no loss.
    #[must_use]
    pub const fn but_lost(self) -> Self {
        Self(self.0 & (Self::LOST - 1))
    }

    /// Whether a message that may not be dropped was lost.
    #[must_use]
    pub const fn loses_blocking(self) -> bool {
        self.0 & Self::LOST << 1 != 0
    }
}

/// How a send of the batch waits for its link's room, and whether it gives it up past that.
#[derive(Debug, Clone, Copy)]
struct BatchUntil {
    /// What is left of the wait, which the send spends.
    wait_us: u64,
    /// Whether what the batch holds beside the message of the push that sends it goes once none of
    /// the wait is left, or stays open.
    gives_up: bool,
    /// Whether the batch is its sender's to come back for, over a link that waits for nothing: a
    /// place that keeps what its link refused says so of one it holds and lets that sender give it up,
    /// as a batch no one waits for is lost with no one told where its link ends first.
    #[cfg(wz_place_keeps)]
    comes_back: bool,
}

impl BatchUntil {
    /// No wait: the batch leaves now or is given up.
    const fn now() -> Self {
        Self {
            wait_us: 0,
            gives_up: true,
            #[cfg(wz_place_keeps)]
            comes_back: false,
        }
    }

    /// The last offer of a batch its sender came back for, whose wait is over.
    #[cfg(all(wz_place_keeps, feature = "transport-batching"))]
    const fn given_up() -> Self {
        Self {
            comes_back: true,
            ..Self::now()
        }
    }

    /// Whether the batch's sender came back for it and gives it up now.
    #[cfg(wz_place_keeps)]
    const fn ends(self) -> bool {
        self.comes_back && self.gives_up
    }

    /// Whether a batch that finds no room stays open past the offer made of it, over a link whose offers
    /// wait (`PlaceWire::offers_wait`) where `offers_wait`.
    const fn keeps(self, offers_wait: bool) -> bool {
        !self.gives_up || (self.wait_us != 0 && !offers_wait)
    }
}

/// What a send of the batch made of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Batched {
    /// It left, its link failed it, or it is held to be offered again.
    Done,
    /// It was given up for want of room.
    GivenUp,
    /// It found no room and is open still, as it was.
    Kept,
}

#[cfg(wz_data_send)]
impl Batched {
    const fn is_done(self) -> bool {
        matches!(self, Self::Done)
    }
}

/// What a wait for the link's room found: whether there is room, and how long it waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waited {
    /// Whether the link will take another datagram.
    pub room: bool,
    /// How long the wait took, in microseconds.
    pub waited_us: u64,
}

/// How a send place reaches its link and waits for its room.
pub trait PlaceWire {
    /// Offer `datagram`, of `reliable`'s channel on `priority`'s conduit, to the link now,
    /// without waiting. A link with one queue for every lane (a group's socket) reads neither.
    fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer;

    /// [`Self::offer`] of a batch the place keeps where the link has no room for it: answered
    /// [`PlaceOffer::Full`] then, nothing of it taken. The default is a link whose every offer answers
    /// so.
    #[cfg(any(feature = "transport-batching", wz_place_keeps))]
    fn offer_kept(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
        self.offer(datagram, priority, reliable)
    }

    /// Run the host's tasks once and wait at most `wait_us` for the link to take another
    /// datagram. A host whose link cannot tell answers that there is room.
    fn wait_room(&self, wait_us: u64) -> Waited;

    /// Whether the transport's session ended, after which nothing drains its link.
    fn ended(&self) -> bool;

    /// A batch a window filled left on `priority`'s conduit, for a message that did not fit it: the
    /// link may keep it behind a batch a less urgent conduit's window holds open, which the
    /// transport then sends. Asked under the conduit's lock. The default has no other conduit.
    #[cfg(wz_bands_share_ring)]
    fn filled(&self, priority: Priority) {
        let _ = priority;
    }

    /// Whether the place tells its sender that the link failed a batch it handed it
    /// ([`PushOutcome::Lost`]). A wire whose sender counts what it handed its socket as sent (a
    /// group's) says no, and the place records no loss for it, which no one would read.
    const TELLS_LOSS: bool = true;

    /// Whether a batch the link let go for want of room ([`PlaceOffer::NoRoom`]), none of whose
    /// messages is its sender's, is lost as one the link failed: a unicast session's, whose messages
    /// were answered as sent, so no one offers them again. A group's holder counts what its place
    /// gave up and owes it anew, which is the provided answer.
    fn loses_let_go(&self) -> bool {
        false
    }

    /// Whether a send of a batch may answer that the link let it go for want of room
    /// ([`PlaceOffer::NoRoom`]), its message its sender's to offer again. A wire whose every batch its
    /// link did not take is lost to that link says no, and its place carries no step of it.
    const LETS_GO: bool = true;

    /// Messages answered as sent were lost with a batch let go for want of room
    /// ([`Self::loses_let_go`]) as a push sent it, which is answered for its own message alone: for
    /// the wire to tell whoever opened the window they were sent in. The default tells no one.
    #[cfg(feature = "transport-batching")]
    fn lost_ahead(&self) {}

    /// Whether a frame's ask for its room may wait ([`Self::frame_room`]), and a batch's for the room
    /// its link refused it ([`Self::wait_room`]): a link that answers at once is asked with no deadline
    /// made for the frame, and whoever holds a batch it refused waits with the place let go of.
    fn waits_for_room(&self) -> bool {
        true
    }

    /// Let a batch whose messages were answered as sent wait `wait_us` at most for its link's room in
    /// the offers of it, where the link waits there as it does for a frame whose room was asked for
    /// ([`Self::frame_room`]), and answer what the last one left of what it was let. `None` of a link
    /// whose offers wait for nothing, the default, whose wait is [`Self::wait_room`]'s.
    fn let_wait(&self, wait_us: u64) -> Option<u64> {
        let _ = wait_us;
        None
    }

    /// Whether an offer waits in the link for the room it lacks, as long as its sender may: a batch is
    /// then kept (`BatchLend::offer_kept`) only for a sender that gives none up, and not for what of its
    /// wait another offer would spend.
    fn offers_wait(&self) -> bool {
        false
    }

    /// Whether a sender may come back for the chain its link found no room for, which the place
    /// keeps for it (`tx-kept-chain`): not where every send ends in the call that makes it
    /// ([`crate::link::SessionRuntime::SENDS_END_IN_CALL`]), whose place is written without it.
    const KEEPS_CHAINS: bool = true;

    /// When the link's pacing of its fragments (`datagram-fragment-pacing`) next lets the
    /// fragment it refused leave, on the host's clock in microseconds: what the place's holder
    /// wakes on to offer what it keeps again. `None` for a link that refused nothing for its
    /// pacing, which is the provided answer.
    #[cfg(feature = "fragment-pacing")]
    fn paced_due_us(&self) -> Option<u64> {
        None
    }

    /// A datagram of `bytes` bytes the place gave up on: the link had no room for it within
    /// the wait it was allowed, failed it, or was closed. What its holder counts as the
    /// transport's drop.
    fn gave_up(&self, bytes: usize) {
        let _ = bytes;
    }

    /// The batch the place offers next carries `carried`: what losing it loses, for a holder whose
    /// link answers a batch sent before its wire took it, and may drop it unwritten. The default is
    /// a link that is told of none.
    #[cfg(feature = "link-loss-count")]
    fn carries(&self, carried: crate::link::Carried) {
        let _ = carried;
    }

    /// The `messages` of `reliable`'s channel on `priority`'s conduit that the place was handed
    /// and that did not reach the wire: those of a batch it gave up but the one whose push it
    /// answered congested, which that push's sender counts, or the one a chain of fragments
    /// carried once a fragment of it was lost. What its holder counts lost on the link they were
    /// for; the default counts nothing.
    #[cfg(feature = "link-loss-count")]
    fn lost_messages(&self, messages: LostMessages, priority: Priority, reliable: bool) {
        let _ = (messages, priority, reliable);
    }

    /// The `messages` of a batch the place gave up for want of room ([`PlaceOffer::NoRoom`]) that
    /// did not reach the wire, but the one whose push it answered congested, which that push's
    /// sender counts: what its holder charges as the transport's drops, each once. The default
    /// charges nothing.
    #[cfg(feature = "transport-stats")]
    fn dropped_for_room(&self, messages: u32) {
        let _ = messages;
    }

    /// The link's room for a new frame of `reliable`'s channel on `priority`'s conduit, waited
    /// for as `wait` allows: what was found, and how long the wait took. A link whose writer went
    /// answers [`LinkRoom::Gone`] and closes its send gate as it does. A group's link has no room
    /// of its own to ask (a datagram its socket refuses is the place's to keep), so the default
    /// answers that there is room, at once.
    fn frame_room(&self, priority: Priority, reliable: bool, wait: RoomWait) -> RoomAnswer {
        let _ = (priority, reliable, wait);
        RoomAnswer::at_once(LinkRoom::Free)
    }

    /// Whether a chain on `priority`'s conduit, of which `before_last` bytes lie before its last
    /// fragment, may begin within `deadline`: asked once its first fragment is written and before
    /// that fragment is numbered. `None` where it may, and the push's answer where it may not. A
    /// transport that bounds its chains no further admits every one.
    #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
    fn admit_chain(
        &self,
        priority: Priority,
        before_last: usize,
        deadline: &PushDeadline,
    ) -> Option<Result<PushOutcome, SendWireError>> {
        let _ = (priority, before_last, deadline);
        None
    }

    /// Whether the next fragment of a chain may leave where the queue credits fragments: a
    /// transport with a finite budget of them takes one. One without a budget lets every one go.
    #[cfg(all(
        feature = "tx-fragment-credit",
        feature = "transport-fragmentation",
        wz_data_send
    ))]
    fn take_fragment(&self) -> bool {
        true
    }

    /// The answer of a push past the batch in a build that cuts no chain: refused as its codec
    /// refuses a message past a buffer, and never sent whole. The batch is the one both ends
    /// negotiated, the smaller of the two announced
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `if (iam._body._init._batch_size <= param->_batch_size) {`), and the peer reads each frame
    /// into a buffer of that size (same file @ `size_t zbuf_size = param->_batch_size;`), so a
    /// frame past it is a wire the peer cannot take. zenoh-pico built without fragmentation sends
    /// nothing of such a message (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `"Sending the message required fragmentation feature that is deactivated."`).
    #[cfg(all(
        not(all(
            feature = "transport-fragmentation",
            any(feature = "transport-tx-lend", feature = "alloc")
        )),
        wz_data_send
    ))]
    fn past_batch(&self) -> Result<PushOutcome, SendWireError> {
        Ok(PushOutcome::Refused(CodecError::BufferOverflow))
    }
}

/// The messages a send place lost at once ([`PlaceWire::lost_messages`]).
#[cfg(feature = "link-loss-count")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LostMessages {
    /// Every network message a batch given up held, a message sent in fragments counted once, but
    /// the one whose push the place answered congested for that batch (`PlaceState::pushed`). A
    /// chain cut for want of room adds none: what was dropped for room is its sender's to count.
    pub all: u32,
    /// Of those, the ones the send that lost them answers for: the rest was answered as sent.
    pub own: u32,
    /// The bytes of the frame they were given up with.
    pub bytes: usize,
    /// The data messages the place had taken into a frame: of a batch given up, each message that
    /// is no control message (a declaration, an interest), and a message sent in fragments once,
    /// whether a fragment of it was lost or its chain was cut with some of it gone.
    #[cfg(feature = "link-loss-detail")]
    pub framed_data: u32,
}

/// Where a send place writes its batch: bytes lent for one batch at a time, written where they
/// lie and handed to the link with the datagram they hold, as zenoh-pico's transport writes its
/// one buffer and sends it from there (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`).
/// A claim lasts from the batch's first write to its offer: the link's answer that it took the
/// datagram, failed it or is closed ends it, and its answer that it has no room leaves it, the
/// datagram kept or offered again where it lies.
///
/// The bytes of the claimed batch are its [`BatchBytes`]; the claim and the offer go through
/// the wire `W` the batch leaves by, which a lender whose bytes its link lends asks for them.
pub trait BatchLend<W: PlaceWire + ?Sized>: BatchBytes {
    /// Claim bytes from `wire` for a new batch of up to `want` bytes, opened as `what` says:
    /// whether there are any now.
    fn claim(&mut self, wire: &W, want: usize, what: BatchFor) -> bool;

    /// [`Self::claim`] made with the ask of `wire`'s link for the room of the batch's frame,
    /// waited for as `wait` says, or not asked at all where it is `None`: the
    /// bytes are claimed only where the link has the room. What it answered, and how much of the
    /// wait it spent. A lender whose link lends its bytes
    /// with its room takes both in one ask; every other asks the wire ([`PlaceWire::frame_room`])
    /// and then claims.
    #[cfg(wz_data_send)]
    fn reserve(
        &mut self,
        wire: &W,
        want: usize,
        what: BatchFor,
        wait: Option<RoomWait>,
    ) -> (Reserved, u64) {
        let mut waited_us = 0;
        if let Some(wait) = wait {
            let answer = wire.frame_room(what.priority, what.reliable, wait);
            waited_us = answer.waited_us;
            if answer.room != LinkRoom::Free {
                return (Reserved::NoRoom(answer.room), waited_us);
            }
        }
        let claimed = if self.claim(wire, want, what) {
            Reserved::Claimed
        } else {
            Reserved::Unlent
        };
        (claimed, waited_us)
    }

    /// Whether [`Self::offer`] may answer [`PlaceOffer::Full`]: where the build's one lender never
    /// does, the wait of a batch that holds its sender's message alone is not read. Says nothing of
    /// [`Self::offer_kept`], which every lender may answer so.
    const OFFERS_FULL: bool = true;

    /// Offer the first `len` bytes of the claimed batch, a frame of `reliable`'s channel on
    /// `priority`'s conduit, to `wire`: [`PlaceOffer::Full`] leaves the claim, and every other
    /// answer ends it.
    fn offer(&mut self, wire: &W, len: usize, priority: Priority, reliable: bool) -> PlaceOffer;

    /// [`Self::offer`] of a batch the place keeps where the link has no room for it:
    /// [`PlaceOffer::Full`] then, whatever a plain offer of it answers, the claim standing as it did.
    /// The default is a lender whose every offer answers so.
    #[cfg(any(feature = "transport-batching", wz_place_keeps))]
    fn offer_kept(
        &mut self,
        wire: &W,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        self.offer(wire, len, priority, reliable)
    }

    /// [`Self::offer_kept`] of a batch the place `keeps` where the link has no room for it, and
    /// [`Self::offer`] of any other.
    #[cfg(any(feature = "transport-batching", wz_place_keeps))]
    #[inline(always)]
    fn offer_as(
        &mut self,
        wire: &W,
        len: usize,
        (priority, reliable): (Priority, bool),
        keeps: bool,
    ) -> PlaceOffer {
        if keeps {
            self.offer_kept(wire, len, priority, reliable)
        } else {
            self.offer(wire, len, priority, reliable)
        }
    }

    /// [`Self::offer_kept`] of a batch a window filled, which the link may leave in its ring for the
    /// batches behind it (`BoxedLinkDriver::ring_offer`). The default offers it as any batch.
    #[cfg(any(wz_link_parks, test))]
    fn offer_parked(
        &mut self,
        wire: &W,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        #[cfg(any(feature = "transport-batching", wz_place_keeps))]
        {
            self.offer_kept(wire, len, priority, reliable)
        }
        #[cfg(not(any(feature = "transport-batching", wz_place_keeps)))]
        {
            self.offer(wire, len, priority, reliable)
        }
    }

    /// End the claim with nothing offered.
    fn release(&mut self, wire: &W);

    /// Whether the claimed bytes are still the claim's. A lender whose bytes can be taken back
    /// while they are claimed (a link that went with what it lent) ends the claim and answers
    /// `false`, and the batch written in them is lost.
    fn holds_claim(&mut self, wire: &W) -> bool {
        let _ = wire;
        true
    }

    /// The answer of a push whose batch the lender lent no bytes for: the room it waits for is
    /// not there. A lender that refuses the push for it counts the refusal here, and not as it
    /// lends nothing: what is claimed for no message is no message refused.
    #[cfg(wz_data_send)]
    fn unlent(&self, wire: &W) -> Result<PushOutcome, SendWireError> {
        let _ = wire;
        Ok(PushOutcome::Congested)
    }

    /// The answer for a frame that did not fit bytes it was claimed that end before the batch
    /// does, the claim let go: a lender that lends only whole batches never gives one.
    #[cfg(wz_data_send)]
    fn fell_short(&self, wire: &W) -> Result<PushOutcome, SendWireError> {
        self.unlent(wire)
    }

    /// Write a frame sent whole of `reliable`'s channel on `priority`'s conduit into bytes
    /// `wire`'s link lends with its room, and hand it over in the same call, recording nothing of
    /// them: `frame` writes it into the bytes it is handed, held to `want`, and answers how many
    /// it wrote. The room is waited for within `deadline`, which the wait spends. A frame that
    /// leaves in the call that wrote it needs no claim that outlives the call; a lender without
    /// this call sends it through one.
    #[cfg(wz_whole_frames)]
    fn send_whole(
        &mut self,
        wire: &W,
        priority: Priority,
        reliable: bool,
        want: usize,
        deadline: &mut PushDeadline,
        frame: &mut dyn FnMut(&mut [u8]) -> Result<usize, CodecError>,
    ) -> WholeFrame {
        let _ = (wire, priority, reliable, want, deadline, frame);
        WholeFrame::Claim { room_asked: false }
    }
}

/// What a batch is claimed for: the lane of the frame it opens with, and what that frame is,
/// which a lender that counts where it lent each kind reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchFor {
    /// The conduit of the frame.
    pub priority: Priority,
    /// Whether the frame rides the reliable channel.
    pub reliable: bool,
    /// What the frame is.
    pub kind: BatchKind,
    /// Whether the frame's sender holds a promise of its room, which its bytes are then lent under
    /// (`crate::link::BoxedLinkDriver::tx_lend_promised`).
    #[cfg(feature = "room-promises")]
    pub promised: bool,
}

/// How a claim asks its link for the room of the frame it opens.
#[cfg(wz_data_send)]
enum RoomAsk<'d> {
    /// With the bytes, waited for within the message's deadline, which the wait spends
    /// (`BatchLend::reserve`).
    Within(&'d mut PushDeadline),
    /// With the bytes, of a link that answers at once, for which no deadline is made.
    AtOnce {
        /// Whether the message may be dropped where the link has no room.
        droppable: bool,
    },
    /// Not with the bytes: the room was asked before, or the frame's is not the link's to give.
    Asked,
    /// Not at all: the sender holds a promise of the room, which the bytes are lent under.
    #[cfg(feature = "room-promises")]
    Promised,
}

#[cfg(wz_data_send)]
impl RoomAsk<'_> {
    /// The ask of a frame whose room is not asked with its bytes: asked before the claim, or,
    /// `promised`, held by its sender's promise; a build that splits no lend by promise lends both
    /// alike.
    fn not_with_bytes(promised: bool) -> Self {
        #[cfg(feature = "room-promises")]
        if promised {
            return Self::Promised;
        }
        #[cfg(not(feature = "room-promises"))]
        let _ = promised;
        Self::Asked
    }
}

/// What became of a frame sent whole that a lender was asked to write and hand over in one call
/// ([`BatchLend::send_whole`]).
#[cfg(wz_whole_frames)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WholeFrame {
    /// Sent through a claim instead: the lender has no such call (`room_asked` false), or its link
    /// answered room and lent no bytes with it (`room_asked` true), the room the frame's.
    Claim {
        /// Whether the link was asked for the frame's room and answered that it has it.
        room_asked: bool,
    },
    /// The link has no room for it, or its writer went: nothing written, nothing lent.
    NoRoom(LinkRoom),
    /// The frame does not fit the bytes lent, which went back: sent through a claim, as a chain
    /// where it is past the batch.
    Past,
    /// Its codec refused it; the bytes went back.
    Refused(CodecError),
    /// Written in `len` bytes and handed over; what the link made of it as `offered` says: sent,
    /// failed, or let go for want of room.
    Handed {
        /// What the link made of it.
        offered: PlaceOffer,
        /// The frame's bytes.
        len: usize,
    },
}

/// What a lender answered a claim of bytes for a new batch made with the ask of its link's room
/// for the batch's frame ([`BatchLend::reserve`]): the room and the bytes are one reservation.
#[cfg(wz_data_send)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reserved {
    /// The link has the room, and the bytes are the batch's.
    Claimed,
    /// The link has the room and lent no bytes for the batch.
    Unlent,
    /// The link has no room for the frame ([`LinkRoom::Congested`]), or its writer went
    /// ([`LinkRoom::Gone`]): nothing is claimed.
    NoRoom(LinkRoom),
}

/// What the frame a batch opens with is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchKind {
    /// A frame sent whole in the call that wrote it.
    Frame,
    /// A frame a batch window holds open for the messages after it.
    Batch,
    /// A fragment of a chain, or the stop fragment that cuts one.
    Fragment,
}

/// The bytes of the batch a [`BatchLend`] lends, read and written with no wire.
pub trait BatchBytes {
    /// The most bytes a batch it lends holds.
    fn capacity(&self) -> usize;

    /// The claimed batch's bytes, to write it into.
    fn bytes(&mut self) -> &mut [u8];

    /// The first `len` bytes of the claimed batch, as written.
    fn written(&self, len: usize) -> &[u8];

    /// The claimed batch holds its first frame, of what it was claimed for.
    fn began(&mut self) {}

    /// The claimed batch is opened again as `what` says, its bytes kept: the chain of a message
    /// the frame they were claimed for could not hold begins in them.
    fn reopened(&mut self, what: BatchFor) {
        let _ = what;
    }

    /// Whether the batch may stay open for the messages after its first, where a window holds
    /// it: a lender whose bytes another batch waits for has it leave with that message.
    fn keeps_open(&self) -> bool {
        true
    }
}

/// The bytes of a place that holds its batch itself: one buffer, free for each batch the place
/// writes, as a group's transport keeps one.
#[derive(Debug)]
pub struct OwnBatch<B>(B);

impl<B> OwnBatch<B> {
    /// `bytes`, lent to each batch in turn.
    pub const fn new(bytes: B) -> Self {
        Self(bytes)
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> BatchBytes for OwnBatch<B> {
    fn capacity(&self) -> usize {
        self.0.as_ref().len()
    }

    fn bytes(&mut self) -> &mut [u8] {
        self.0.as_mut()
    }

    fn written(&self, len: usize) -> &[u8] {
        self.0.as_ref().get(..len).unwrap_or_default()
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>, W: PlaceWire + ?Sized> BatchLend<W> for OwnBatch<B> {
    fn claim(&mut self, _wire: &W, _want: usize, _what: BatchFor) -> bool {
        true
    }

    fn offer(&mut self, wire: &W, len: usize, priority: Priority, reliable: bool) -> PlaceOffer {
        wire.offer(self.written(len), priority, reliable)
    }

    #[cfg(any(feature = "transport-batching", wz_place_keeps))]
    fn offer_kept(
        &mut self,
        wire: &W,
        len: usize,
        priority: Priority,
        reliable: bool,
    ) -> PlaceOffer {
        wire.offer_kept(self.written(len), priority, reliable)
    }

    fn release(&mut self, _wire: &W) {}
}

/// The bytes of a place over its transport's transmit ring (`docs/design/link-tx-ring.md`):
/// each batch is the ring's one reservation, claimed before its frame is numbered, written in
/// place and committed as the place sends it. A ring with no room refuses the claim, so a push
/// it has no room for is answered before anything of it is numbered or written; a commit within
/// its claim cannot fail, so a batch that held a pushed message always leaves. The ring's reader, the link,
/// writes the committed batches to the wire on its own steps.
///
/// One place sends every conduit's frames over the ring, as a group's does, so a frame of another
/// lane sends the open batch before it claims its own and the records leave in the order the
/// batches were committed, as zenoh-pico's one buffer per transport orders them
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`).
#[derive(Debug)]
pub struct RingBatch<'r, 'a, C: CellFlag> {
    ring: &'r TxRing<'a, C>,
    held: Option<Reservation<'a>>,
}

impl<'r, 'a, C: CellFlag> RingBatch<'r, 'a, C> {
    /// The batches of a place written over `ring`.
    pub const fn over(ring: &'r TxRing<'a, C>) -> Self {
        Self { ring, held: None }
    }
}

impl<C: CellFlag> BatchBytes for RingBatch<'_, '_, C> {
    fn capacity(&self) -> usize {
        self.ring.max_record()
    }

    fn bytes(&mut self) -> &mut [u8] {
        match self.held.as_mut() {
            Some(held) => self.ring.bytes_mut(held),
            None => &mut [],
        }
    }

    fn written(&self, len: usize) -> &[u8] {
        self.held.as_ref().map_or(&[], |held| {
            self.ring.bytes(held).get(..len).unwrap_or_default()
        })
    }
}

impl<C: CellFlag, W: PlaceWire + ?Sized> BatchLend<W> for RingBatch<'_, '_, C> {
    /// A reservation of `want` bytes, or none where the ring has no room for them now.
    fn claim(&mut self, _wire: &W, want: usize, _what: BatchFor) -> bool {
        if let Some(stale) = self.held.take() {
            self.ring.abort(stale);
        }
        self.held = self.ring.reserve(want);
        self.held.is_some()
    }

    /// The batch committed to the ring: the link takes it from there. A batch longer than its
    /// reservation is refused whole and lost, as a send the stack failed.
    fn offer(&mut self, _wire: &W, len: usize, _priority: Priority, _reliable: bool) -> PlaceOffer {
        match self.held.take() {
            Some(held) => {
                if self.ring.commit(held, len) == len {
                    PlaceOffer::Sent
                } else {
                    PlaceOffer::Failed
                }
            }
            None => PlaceOffer::Closed,
        }
    }

    fn release(&mut self, _wire: &W) {
        if let Some(held) = self.held.take() {
            self.ring.abort(held);
        }
    }
}

/// How a message rides the frame of its conduit, beside the lane it asks for: one byte that goes
/// with the message from its sender to its place, as no message is more than one of these.
///
/// Its bits are what is read of it, so no read of it compares: the lowest says whether a hold of the
/// replies takes it, and what lies above counts the messages its body lays out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Rides {
    /// One message, held by nothing but its conduit's windows.
    Alone = 1 << 1,
    /// A reply that may wait in its conduit's open frame while a link's read holds its replies, so
    /// that it leaves with the `Final` after it. A group holds none.
    #[cfg(feature = "transport-batching")]
    HeldReply = 1 << 1 | 1,
    /// A body that lays out two messages of the session's, a key expression's beside the one made
    /// on it (`SessionLinkActions::dispatch_beside`), or a declaration ahead of its end
    /// (`multicast_tx::multicast_tx_declaration_behind`): both are lost with their frame
    /// ([`LostMessages::all`]).
    #[cfg(feature = "link-loss-count")]
    Pair = 2 << 1,
    /// A body that lays out three: a group's ask for what stands on a key (`group_ask::KeyedAsk`).
    #[cfg(feature = "link-loss-count")]
    Three = 3 << 1,
    /// One of four: that ask with one beside it (`group_ask::AsksBeside`).
    #[cfg(feature = "link-loss-count")]
    Four = 4 << 1,
    /// One of five: that ask with two.
    #[cfg(feature = "link-loss-count")]
    Five = 5 << 1,
    /// One of six: that ask with the three there are.
    #[cfg(feature = "link-loss-count")]
    Six = 6 << 1,
}

impl Rides {
    /// Whether the message is a reply its link's read may hold.
    #[cfg(feature = "transport-batching")]
    #[inline(always)]
    pub const fn is_held(self) -> bool {
        self as u8 & 1 != 0
    }

    /// How many messages the body lays out.
    #[inline(always)]
    pub const fn messages(self) -> u32 {
        (self as u8 >> 1) as u32
    }
}

/// What the place reads of a message: the lane it asks for, and how it waits and leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceMessage {
    /// The priority it is sent at, before the transport maps it to a conduit it runs.
    pub priority: Priority,
    /// Whether it rides the reliable channel.
    pub reliable: bool,
    /// Whether it leaves at once with the frame it joins.
    pub express: bool,
    /// Whether it may be dropped when the socket has no room within its wait.
    pub droppable: bool,
    /// Whether it is a control message (a declaration, an interest), whatever conduit it rides:
    /// what its loss is told apart by ([`LostMessages::framed_data`]).
    #[cfg(feature = "link-loss-detail")]
    pub control: bool,
    /// How it rides its frame, which says how many messages its body lays out.
    pub rides: Rides,
}

#[cfg(wz_data_send)]
impl PlaceMessage {
    /// What the place reads of `outbound`, sent through `queue`.
    pub fn of(outbound: &Outbound, queue: &crate::session_init_params::TxQueueConf) -> Self {
        Self {
            priority: outbound.conduit.priority,
            reliable: outbound.conduit.reliable,
            express: outbound.express(),
            droppable: outbound.droppable(queue),
            #[cfg(feature = "link-loss-detail")]
            control: outbound.conduit.priority == Priority::Control,
            rides: outbound.conduit.rides,
        }
    }
}

/// How a message rides the place, as its sender decides: whether it joins the open frame of its
/// lane and leaves the batch open behind it (a batch window it belongs to is open), and whether
/// the sender holds the link's room for it, so none is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceRide {
    /// Whether the message rides a batch window.
    pub in_window: bool,
    /// Whether the sender holds the link's room for the message.
    pub reserved: bool,
}

/// The conduit and channel a frame rides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lane {
    priority: Priority,
    reliable: bool,
}

/// The lane of a frame a message opens, and its number, which is the lane's next until the link took
/// the batch.
#[cfg(wz_data_send)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameHead {
    lane: Lane,
    sn: Sn,
}

/// What the batch holds, by the head that opens it: its lane and, of a fragment, its number lie beside
/// (`PlaceState::lane`, `PlaceState::sn`), read as they are whichever it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// No frame and no fragment: nothing, or one message of the lean transport, which nothing joins
    /// and no number counts, as a lean peer reads one message a batch.
    Nothing,
    /// A frame, no part of a chain, which a message of its lane may join. Its number is its lane's
    /// next, as nothing else takes one while the batch holds it.
    Frame,
    /// A fragment more of whose message is behind it: once it left, its peer holds some of that.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    Part,
    /// The last fragment of a chain, or one that carries nothing: once it left, its peer holds
    /// nothing of what it staged.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    End,
}

#[cfg(wz_data_send)]
impl FrameHead {
    /// The header of the frame this opens, laid out next in `out`.
    fn open(self, out: &mut Layout<'_>) {
        let Lane { priority, reliable } = self.lane;
        begin_frame(
            out,
            crate::sn::to_wire(self.sn),
            frame_flags(reliable),
            ext_qos(priority),
        );
    }
}

/// A transport's send place, its batch written where its lender `L` lends the bytes and its
/// frames numbered from the counts of the `C` conduits it sends on: a group's every conduit the
/// group carries ([`GROUP_SN_CONDUITS`]), a link's its one.
///
/// What it does with its batch is one body, whatever lends the bytes, numbers the frames and
/// carries the datagrams: each call reaches its lender and its wire through one adapter. A build
/// with a link's place and a group's compiles that body once for both, over the adapter and the
/// numbers as one type; a build with one place compiles it for that place alone.
///
/// Laid out as declared (`repr(C)`; `peer_row`, "Lines"): the state ends in what each message reads
/// and writes, which the lender and the numbers follow.
#[derive(Debug)]
#[repr(C)]
pub struct SendPlace<L, const C: usize = GROUP_SN_CONDUITS> {
    state: PlaceState,
    lend: L,
    /// The next number of each conduit and channel the place sends on.
    sns: PlaceSn<[[Sn; 2]; C]>,
}

/// What a send place keeps of its batch, beside the bytes it lies in and the numbers its frames
/// take: the state its one body writes.
///
/// Laid out as declared (`repr(C)`), what each message reads and writes last (`peer_row`, "Lines").
#[derive(Debug)]
#[repr(C)]
struct PlaceState {
    /// The chain kept for the sender that comes back for it (`PushDeadline::keeps_chain`): no
    /// other message is written on the place until that sender goes on with it or lets it go.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    kept: Option<KeptChain>,
    /// The digest of the message the kept chain was cut from, where only its bytes tell it
    /// (`tx_deadline::MANY_MESSAGES`): read of a chain kept under such a name alone.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        wz_data_send
    ))]
    digest: u64,
    /// The lane whose chain was cut behind the kept datagram, its stop fragment sent once that
    /// leaves.
    #[cfg(all(
        feature = "tx-fragment-credit",
        wz_place_keeps,
        all(
            feature = "transport-fragmentation",
            any(feature = "transport-tx-lend", feature = "alloc")
        ),
        wz_data_send
    ))]
    stop: Option<Lane>,
    limits: GroupTxLimits,
    /// How many bytes of the batch are written.
    len: usize,
    /// The number of the fragment the batch holds, read where it holds one.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    sn: Sn,
    /// How many messages the batch's frame holds: what is read of an open one
    /// (`SendPlace::open_messages`), and what the loss of a batch loses.
    #[cfg(any(feature = "transport-batching", wz_place_loss))]
    messages: u32,
    /// What the batch's loss loses of the messages the place was handed.
    #[cfg(wz_place_loss)]
    loss: BatchLoss,
    /// Whether the lender's bytes are claimed for the batch.
    claimed: bool,
    /// Whether the batch holds a frame or a fragment.
    holds: Holds,
    /// The lane the batch rides, of every batch written: its frame's or fragment's, or the lean
    /// message's.
    lane: Lane,
    /// Whether a datagram the socket refuses is kept rather than waited on: a group's under the
    /// `multicast-send-hold` policy, and a link's, whose link refuses a batch it cannot begin
    /// yet. A build with neither holds nothing.
    #[cfg(wz_place_keeps)]
    keeps_refused: bool,
    /// Whether the link failed a batch since a push or a flush last began: what it answers
    /// ([`PlaceState::pushed`]).
    lost: bool,
    /// Whether the batch is a datagram the socket refused, kept for the next write.
    #[cfg(wz_place_keeps)]
    held: bool,
    /// Whether the datagram kept is one a sender comes back for and may give up.
    #[cfg(wz_place_keeps)]
    awaited: bool,
    /// Whether the batch window is open.
    #[cfg(feature = "transport-batching")]
    window: bool,
    /// Whether the open batch holds a message that may not be dropped: what how long its room is
    /// waited for goes by, and who gives it up ([`PlaceState::send_within`], [`BatchWait`]).
    #[cfg(feature = "transport-batching")]
    blocks: bool,
    /// The channels, a bit each (`PlaceSn::channel`), whose last chain left in part, with no stop
    /// fragment behind it: the next chain there begins with a fragment that carries nothing
    /// (`Self::chain`).
    #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
    broken: u16,
}

// What each message reads and writes of the state is no longer than one line, and what a build that
// counts the messages it loses counts them by.
const _: () = {
    #[cfg(wz_place_loss)]
    const COUNTED: usize = core::mem::size_of::<BatchLoss>();
    #[cfg(not(wz_place_loss))]
    const COUNTED: usize = 0;
    assert!(
        core::mem::size_of::<PlaceState>() - core::mem::offset_of!(PlaceState, limits)
            <= 64 + COUNTED
    );
};

/// What a batch's loss loses of the messages the place was handed: every message its frame holds,
/// or the one message a chain of fragments carries, counted once however many of its fragments
/// are lost and whatever its last one does. A stop fragment carries none.
#[cfg(wz_place_loss)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct BatchLoss {
    chain: ChainLoss,
    /// Whether the message being written adds one to `data`, which a control message does not.
    #[cfg(all(feature = "link-loss-detail", wz_data_send))]
    writes_data: bool,
    /// How many data messages the batch's frame holds, or the chain being sent carries.
    #[cfg(feature = "link-loss-detail")]
    data: u32,
}

/// Which fragment of a chain the batch is, and whether the chain being sent lost one already: in
/// one byte, which is what a place that counts no data apart has left of the line its hot words
/// lie in ([`PlaceState`]).
#[cfg(wz_place_loss)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ChainLoss(u8);

#[cfg(wz_place_loss)]
impl ChainLoss {
    /// The batch is a fragment.
    const FRAGMENT: u8 = 1;
    /// Fragments follow the one the batch is.
    const MORE: u8 = 1 << 1;
    /// A fragment of the chain being sent was lost, which loses its message.
    const LOST: u8 = 1 << 2;
    /// The fragment the batch is begins its chain.
    #[cfg(feature = "link-loss-count")]
    const FIRST: u8 = 1 << 3;

    /// The batch is a fragment, its chain's first where `first` says so, followed by more where
    /// `more` does.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    fn is_fragment(&mut self, first: bool, more: bool) {
        let more = if more { Self::MORE } else { 0 };
        self.0 = self.0 & Self::LOST | Self::FRAGMENT | more;
        #[cfg(feature = "link-loss-count")]
        if first {
            self.0 |= Self::FIRST;
        }
        #[cfg(not(feature = "link-loss-count"))]
        let _ = first;
    }

    /// The batch is no fragment from here on: `Some(more)` where it was one, and whether
    /// fragments follow it.
    fn take_fragment(&mut self) -> Option<bool> {
        let was = self.0;
        self.0 = was & Self::LOST;
        (was & Self::FRAGMENT != 0).then_some(was & Self::MORE != 0)
    }

    /// Whether the chain being sent lost a fragment.
    fn lost(self) -> bool {
        self.0 & Self::LOST != 0
    }

    /// Say whether the chain being sent lost a fragment.
    fn set_lost(&mut self, lost: bool) {
        self.0 = self.0 & !Self::LOST | if lost { Self::LOST } else { 0 };
    }
}

#[cfg(wz_place_loss)]
impl BatchLoss {
    /// The message that is written from here on is `message`.
    #[cfg(all(feature = "link-loss-detail", wz_data_send))]
    #[inline]
    fn writes(&mut self, message: &PlaceMessage) {
        self.writes_data = !message.control;
    }

    /// The batch is a frame.
    #[cfg(wz_data_send)]
    fn opened(&mut self) {
        self.chain.take_fragment();
        #[cfg(feature = "link-loss-detail")]
        {
            self.data = u32::from(self.writes_data);
        }
    }

    /// The message being written joined the batch's frame.
    #[cfg(all(feature = "link-loss-detail", wz_data_send))]
    fn joined(&mut self) {
        // No batch holds messages enough to wrap the count.
        self.data = self.data.wrapping_add(u32::from(self.writes_data));
    }

    /// The message that joined the batch's frame last is out of it again.
    #[cfg(all(
        feature = "link-loss-detail",
        feature = "transport-batching",
        wz_data_send
    ))]
    fn left_out(&mut self) {
        self.data = self.data.saturating_sub(u32::from(self.writes_data));
    }

    /// A fragment written, the chain's first where `first` says so, followed by more where
    /// `more` does.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    fn fragment(&mut self, first: bool, more: bool) {
        if first {
            self.chain.set_lost(false);
            #[cfg(feature = "link-loss-detail")]
            {
                self.data = u32::from(self.writes_data);
            }
        }
        self.chain.is_fragment(first, more);
    }

    /// The batch, its frame holding `messages`, was given up for want of room, and the push that
    /// wrote the last `own` of them answers so (`PlaceState::pushed`): what its loss loses but
    /// those, which are their sender's to count as dropped, as a message that found no room before
    /// it was written is. A fragment's chain is that message whole.
    #[cfg(wz_data_send)]
    fn answered(&mut self, messages: u32, own: u32) -> u32 {
        if self.chain.take_fragment().is_some() {
            self.chain.set_lost(false);
            return 0;
        }
        #[cfg(feature = "link-loss-detail")]
        {
            self.data = self.data.saturating_sub(u32::from(self.writes_data));
        }
        messages.saturating_sub(own)
    }

    /// What a link loses that answers the batch sent, a frame holding `messages` or a fragment of a
    /// chain at `priority`, and drops it unwritten: the message of a chain with its last fragment,
    /// unless it lost one before, which is counted as that one leaves.
    #[cfg(feature = "link-loss-count")]
    fn carries(self, messages: u32, priority: Priority) -> crate::link::Carried {
        use crate::link::{Carried, ChainPlace};
        let chain = self.chain.0;
        let first = chain & ChainLoss::FIRST != 0;
        let ends = chain & (ChainLoss::MORE | ChainLoss::LOST) == 0;
        let (carried, loses) = if chain & ChainLoss::FRAGMENT == 0 {
            (Carried::messages(messages), messages != 0)
        } else if first && ends {
            // A chain of one fragment is a message whole, with none before it to end.
            (Carried::messages(1), true)
        } else {
            let place = match (first, ends) {
                (_, true) => ChainPlace::Last,
                (true, false) => ChainPlace::First,
                (false, false) => ChainPlace::Later,
            };
            (Carried::fragment(place, priority), ends)
        };
        #[cfg(feature = "link-loss-detail")]
        if loses {
            return carried.of_data(self.data);
        }
        #[cfg(not(feature = "link-loss-detail"))]
        let _ = loses;
        carried
    }

    /// The batch left (`sent`) or was given up, its frame holding `messages`: how many messages
    /// that loses, none counted twice, `data` of them data where any is.
    fn settled(&mut self, sent: bool, messages: u32) -> u32 {
        match self.chain.take_fragment() {
            None if sent => 0,
            None => messages,
            Some(true) => {
                self.chain.set_lost(self.chain.lost() || !sent);
                0
            }
            Some(false) => {
                let lost = !sent || self.chain.lost();
                self.chain.set_lost(false);
                u32::from(lost)
            }
        }
    }
}

/// A message's chain whose fragment past its first found no room, blocking or droppable, kept for
/// the sender that comes back with the message (`PushDeadline::keeps_chain`): that sender, the chain's
/// lane, and the plan of what is left of it, sent back to the fragment that found no room
/// (`FragmentPlan::back_to`), which is written first when the sender comes back. Its number is
/// not taken, so the lane's next number is that fragment's.
///
/// The chain goes on only with the message it was cut from. The sender's name is that message's
/// own, so nothing of it is read again to know it: a sender that waits comes back at every look
/// at its link. What its sender may write otherwise on a later pass is the way the message names
/// its key, and one of another length is another message, whose bytes do not go on where the kept
/// ones ended: the kept chain is then cut and the message sent as a chain of its own. One of the
/// same length names the same key by another id, which lies before every byte still to leave.
///
/// A sender that sends more than one message under its name says so
/// (`tx_deadline::MANY_MESSAGES`), and the digest of the message's bytes (`message_digest`) is
/// kept beside the chain and asked of each message it comes back with.
#[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
#[derive(Debug, Clone, Copy)]
struct KeptChain {
    /// [`NO_SENDER`] for a chain no one comes back for.
    sender: u64,
    // Asked only by the sender that comes back with a message (`PlaceState::resume_chain`), which
    // a build without a body codec has none of.
    #[cfg(wz_data_send)]
    lane: Lane,
    plan: crate::frame_encode::FragmentPlan,
    /// Whether no other sender cuts it (`PushDeadline::to_the_end`).
    #[cfg(wz_chain_to_end)]
    to_end: bool,
}

/// The sender of a chain its own gave up ([`SendPlace::give_chain`]): no send is named so
/// (`SessionLinkActions::set_chain_sender`).
#[cfg(all(
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    wz_data_send
))]
const NO_SENDER: u64 = 0;

/// The digest of the bytes `body` writes (FNV-1a, 64 bits), zero for a body that refuses its
/// message: what a kept chain of a sender of many messages tells its message by (`KeptChain`),
/// taken once as it is kept and once as its sender comes back.
#[cfg(all(
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    wz_data_send
))]
// Out of line: the chain that keeps its message and the return that asks for it each take the
// digest, and the encode inlined at both cost more than the call.
#[inline(never)]
fn message_digest(body: WireWriter<'_>) -> u64 {
    let mut digest = DIGEST_START;
    let mut on = |bytes: &[u8]| {
        #[cfg(test)]
        DIGESTED.with(|read| read.set(read.get() + bytes.len()));
        digest = digest_on(digest, bytes);
        Ok(())
    };
    match body.call(&mut Layout::in_turn(crate::tx_buf::InTurn::new(&mut on))) {
        Ok(()) => digest,
        Err(_) => 0,
    }
}

// How many bytes this thread's digests read (`message_digest`).
#[cfg(all(
    test,
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    wz_data_send
))]
std::thread_local! {
    static DIGESTED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The digest of no bytes (`message_digest`).
#[cfg(all(
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    wz_data_send
))]
const DIGEST_START: u64 = 0xcbf2_9ce4_8422_2325;

/// `digest` gone on over `bytes` (`message_digest`).
#[cfg(all(
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    wz_data_send
))]
fn digest_on(digest: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(digest, |digest, byte| {
        (digest ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What is left of `left_us`, the wait of a sender whose batch found no room on `wire`, once the wire was
/// waited for.
// Out of line: most batches find room, and what the wait keeps would lie in the frame each is sent from.
#[cold]
#[inline(never)]
fn waited_for_room<W: PlaceWire + ?Sized>(wire: &W, left_us: u64) -> u64 {
    // The gap of a fragment its link paces is no want of room: the policy that states it bounds it, and
    // none of it is the sender's wait.
    #[cfg(feature = "fragment-pacing")]
    if wire.paced_due_us().is_some() {
        let _ = wire.wait_room(u64::MAX);
        return left_us;
    }
    // At least a microsecond spent, so room its next offer does not find ends the wait too.
    let waited = wire.wait_room(left_us);
    match waited.room {
        true => left_us.saturating_sub(waited.waited_us.max(1)),
        false => 0,
    }
}

/// The lender, the wire and the numbers of one call of a [`SendPlace`], as the place's body reaches
/// them: one set, so the body is compiled for its place's own lender and wire and each call it makes of
/// them inlines where it is made.
struct IoOf<'a, L, W: ?Sized, S: ?Sized> {
    lend: &'a mut L,
    wire: &'a W,
    /// The numbers, taken as the link answers that it took a frame (`PlaceState::left`).
    sns: &'a mut PlaceSn<S>,
}

/// The counts of a place's conduits, however many it sends on.
trait Counts: AsRef<[[Sn; 2]]> + AsMut<[[Sn; 2]]> {}

impl<T: AsRef<[[Sn; 2]]> + AsMut<[[Sn; 2]]> + ?Sized> Counts for T {}

impl<L, W: PlaceWire + ?Sized, S: ?Sized> IoOf<'_, L, W, S> {
    /// The wire's [`PlaceWire::TELLS_LOSS`].
    #[inline(always)]
    fn tells_loss(&self) -> bool {
        W::TELLS_LOSS
    }
}

impl<L: BatchBytes> SendPlace<L> {
    /// The place of a group framed by `limits`, its batch written where `lend` lends (no more
    /// than the frame budget of it), every conduit numbered from 0. A datagram the socket refuses
    /// is kept where `keeps_refused` says so, and waited on otherwise.
    pub fn new(lend: L, limits: GroupTxLimits, keeps_refused: bool) -> Self {
        let sns = PlaceSn::new(0, limits.sn_mask);
        Self::numbered(lend, sns, limits, keeps_refused)
    }
}

#[cfg(wz_close_asks)]
impl<L: BatchBytes> SendPlace<L, 1> {
    /// The number, on the ring of `ring`, of a frame of the channel `reliable` written elsewhere and
    /// sent behind what the batch holds, which takes its own as it leaves.
    pub(crate) fn next_behind(&self, ring: Sn, reliable: bool) -> Sn {
        let next = self.sns.next(Priority::DEFAULT, reliable) & ring;
        match self.state.holds {
            _ if self.state.lane.reliable != reliable => next,
            Holds::Nothing => next,
            Holds::Frame => crate::sn::increment(ring, next),
            #[cfg(all(
                feature = "transport-fragmentation",
                any(feature = "transport-tx-lend", feature = "alloc"),
                wz_data_send
            ))]
            Holds::Part | Holds::End => crate::sn::increment(ring, self.state.sn),
        }
    }
}

impl<L: BatchBytes, const C: usize> SendPlace<L, C> {
    /// The place framed by `limits` whose frames take their numbers from `sns`, its batch
    /// written where `lend` lends, a refused datagram kept where `keeps_refused` says so.
    pub fn numbered(
        lend: L,
        sns: PlaceSn<[[Sn; 2]; C]>,
        limits: GroupTxLimits,
        keeps_refused: bool,
    ) -> Self {
        #[cfg(not(wz_place_keeps))]
        let _ = keeps_refused;
        Self {
            lend,
            sns,
            state: PlaceState {
                claimed: false,
                limits,
                #[cfg(wz_place_keeps)]
                keeps_refused,
                len: 0,
                #[cfg(all(
                    feature = "transport-fragmentation",
                    any(feature = "transport-tx-lend", feature = "alloc"),
                    wz_data_send
                ))]
                sn: 0,
                holds: Holds::Nothing,
                lane: Lane {
                    priority: Priority::DEFAULT,
                    reliable: true,
                },
                lost: false,
                #[cfg(wz_place_keeps)]
                held: false,
                #[cfg(wz_place_keeps)]
                awaited: false,
                #[cfg(feature = "transport-batching")]
                window: false,
                #[cfg(feature = "transport-batching")]
                blocks: false,
                #[cfg(all(
                    feature = "tx-fragment-credit",
                    wz_place_keeps,
                    all(
                        feature = "transport-fragmentation",
                        any(feature = "transport-tx-lend", feature = "alloc")
                    ),
                    wz_data_send
                ))]
                stop: None,
                #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
                broken: 0,
                #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
                kept: None,
                #[cfg(all(
                    feature = "tx-kept-chain",
                    feature = "transport-fragmentation",
                    wz_data_send
                ))]
                digest: 0,
                #[cfg(any(feature = "transport-batching", wz_place_loss))]
                messages: 0,
                #[cfg(wz_place_loss)]
                loss: BatchLoss::default(),
            },
        }
    }

    /// Start every conduit and channel at `initial_sn`, the origin stated for the group's link.
    pub fn start_at(&mut self, initial_sn: u64) {
        self.sns.start_at(crate::sn::from_wire(initial_sn));
    }

    /// The number the next frame of `(priority, reliable)` takes.
    pub fn next_sn(&self, priority: Priority, reliable: bool) -> Sn {
        self.sns.next(priority, reliable)
    }

    /// Write into `on` the next number of each conduit and channel the group's JOIN states (each
    /// priority's where the group carries priorities, the default conduit's otherwise). A frame the
    /// batch still holds took none yet, so a member told them still takes it when it leaves.
    pub fn advertise(&self, on: &mut MulticastTxConduits) {
        on.take_next(self.state.limits.qos, |priority, reliable| {
            self.sns.next(priority, reliable)
        });
    }

    /// Whether the batch is a datagram the socket refused.
    pub fn holds(&self) -> bool {
        self.state.held()
    }

    /// The numbers its frames take.
    pub fn numbers(&self) -> &PlaceSn<[[Sn; 2]; C]> {
        &self.sns
    }

    /// The number the last frame of the channel took on the ring of `ring`, before its first the one
    /// before that, or `None` while the rest of a chain waits in the place: zenoh-pico empties the
    /// place it puts a message together in at a number it had
    /// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `_z_wbuf_clear(&peer->common._dbuf_reliable);`).
    #[cfg(all(feature = "codec-frame", feature = "transport-keepalive", wz_data_send))]
    pub(crate) fn last_left(&self, ring: Sn, priority: Priority, reliable: bool) -> Option<Sn> {
        let state = &self.state;
        #[cfg(feature = "transport-fragmentation")]
        {
            let waits = state.held();
            #[cfg(feature = "tx-kept-chain")]
            let waits = waits || state.kept.is_some();
            if waits && state.broken & self.sns.channel(priority, reliable) != 0 {
                return None;
            }
        }
        #[cfg(not(feature = "transport-fragmentation"))]
        let _ = state;
        Some(crate::sn::decrement(
            ring,
            self.sns.count(priority, reliable),
        ))
    }

    /// The numbers its frames take, to start them again or take one for a frame written
    /// elsewhere.
    pub fn numbers_mut(&mut self) -> &mut PlaceSn<[[Sn; 2]; C]> {
        &mut self.sns
    }

    /// Its lender, to read what it counted.
    pub fn lend(&self) -> &L {
        &self.lend
    }

    /// Its lender, to tell it what it lends next or move the bytes it lent.
    pub fn lend_mut(&mut self) -> &mut L {
        &mut self.lend
    }

    /// Frame by `frame_budget` and cut chains on the ring of `sn_mask`: the limits of a
    /// transport whose sender states them with each message, as a link's are its channel's.
    pub fn frame_by(&mut self, frame_budget: usize, sn_mask: Sn) {
        self.state.limits.frame_budget = frame_budget;
        self.sns.on_ring(sn_mask);
    }

    /// The channel and number of the frame open at the end of the batch, which a message of its
    /// lane riding a window joins: `None` where no frame is open.
    pub fn open_frame(&self) -> Option<(bool, Sn)> {
        let Lane { priority, reliable } = self.state.lane;
        (self.state.holds == Holds::Frame && !self.state.held())
            .then(|| (reliable, self.sns.next(priority, reliable)))
    }

    /// How many messages the frame open at the end of the batch holds, none where no frame is open.
    #[cfg(feature = "transport-batching")]
    pub fn open_messages(&self) -> usize {
        match self.open_frame() {
            Some(_) => self.state.messages as usize,
            None => 0,
        }
    }

    /// How many bytes of the batch are written.
    pub fn batch_len(&self) -> usize {
        self.state.len
    }

    /// Whether the place keeps a chain for `sender` (`KeptChain`): nothing else is written on
    /// it until that sender comes back.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    pub fn keeps_chain_for(&self, sender: u64) -> bool {
        self.state
            .kept
            .is_some_and(|kept| same_sender(kept.sender, sender))
    }

    /// Whether the link's next room is owed to what the place keeps: a chain that goes to its end
    /// (`PushDeadline::to_the_end`), or a batch its socket refused. No room of the link is promised
    /// to another sender meanwhile, as a message sent under it would wait behind what is kept.
    #[cfg(wz_chain_to_end)]
    pub fn room_is_owed(&self) -> bool {
        self.state.held() || self.keeps_chain_to_end()
    }

    /// Whether the place keeps a chain that goes to its end (`PushDeadline::to_the_end`), which no
    /// other sender's message is written before or cuts.
    #[cfg(wz_chain_to_end)]
    pub fn keeps_chain_to_end(&self) -> bool {
        self.state.kept.is_some_and(|kept| kept.to_end)
    }

    /// Whether the place keeps a chain under a name `of` answers for.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    pub fn keeps_chain_of(&self, of: &dyn Fn(u64) -> bool) -> bool {
        self.state.kept.is_some_and(|kept| of(kept.sender))
    }

    /// Have the chain the place keeps under a name `of` answers for be kept under `to` from here on.
    /// Under zero, the name of no sender, it is no one's: the next message its link has room for cuts
    /// it, whoever sends it, but for the one it was cut from, sent under a name of many messages
    /// (`tx_deadline::MANY_MESSAGES`), which goes on with it. Given to such a name again it is held
    /// for that sender alone, so only a chain that was kept under one is given up so.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    pub fn give_chain(&mut self, of: &dyn Fn(u64) -> bool, to: u64) {
        if let Some(kept) = self.state.kept.as_mut().filter(|kept| of(kept.sender)) {
            kept.sender = to;
            #[cfg(wz_chain_to_end)]
            {
                kept.to_end = false;
            }
        }
    }

    /// How many fragments of the chain the place keeps for `sender` left before the one that
    /// found no room (`KeptChain`), `None` where it keeps none for that sender: what extends a
    /// droppable message's wait, fragment by fragment (`PushDeadline::drop_wait_us`).
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    pub fn kept_chain_sent(&self, sender: u64) -> Option<usize> {
        self.state
            .kept
            .filter(|kept| same_sender(kept.sender, sender))
            .map(|kept| kept.plan.yielded())
    }

    /// Let go of what the batch holds, unsent, and of the lender's bytes with it: a transport
    /// that starts again.
    pub fn discard<W: PlaceWire + ?Sized>(&mut self, wire: &W)
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        state.discard(&mut io);
    }

    /// Forget what the batch holds: its bytes went with the lender's, so nothing of it is sent or
    /// given back.
    pub fn lose_batch(&mut self) {
        self.state.lose_batch();
    }

    /// [`Self::lose_batch`] of a batch lost with the link it was to leave by: the messages it held,
    /// each answered as sent, for the holder of that link to count lost on it.
    #[cfg(all(
        feature = "link-loss-count",
        feature = "transport-batching",
        feature = "transport-tx-lend",
        feature = "session-unicast",
        wz_data_send
    ))]
    pub(crate) fn lose_batch_with_link(&mut self) -> LostMessages {
        let state = &mut self.state;
        let messages = core::mem::take(&mut state.messages);
        let lost = LostMessages {
            all: state.loss.settled(false, messages),
            own: 0,
            bytes: state.len,
            #[cfg(feature = "link-loss-detail")]
            framed_data: state.loss.data,
        };
        state.lose_batch();
        lost
    }

    /// Open the batch window (zenoh-pico `zp_batch_start`): a message joins the open frame of its
    /// lane until the frame fills, an express message takes it, or the window is flushed or
    /// stopped.
    #[cfg(feature = "transport-batching")]
    pub fn batch_start(&mut self) {
        self.state.window = true;
    }

    /// Close the batch window and send what the batch holds (zenoh-pico `zp_batch_stop`), waited for as
    /// `wait` says ([`Self::flush_within`]).
    #[cfg(feature = "transport-batching")]
    pub fn batch_stop<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        wait: &mut BatchWait,
    ) -> WindowSent
    where
        L: BatchLend<W>,
    {
        self.state.window = false;
        self.flush_within(wire, wait)
    }

    /// Send what the batch holds, waiting at most `wait_us` for the socket's room and giving it up
    /// past that; a kept datagram is offered once more instead (zenoh-pico `zp_batch_flush`).
    /// Whether the link failed it, which loses what it held; a batch still kept is not lost.
    pub fn flush<W: PlaceWire + ?Sized>(&mut self, wire: &W, wait_us: u64) -> bool
    where
        L: BatchLend<W>,
    {
        self.flush_within(wire, &mut BatchWait::up_to(wait_us))
            .loses()
    }

    /// [`Self::flush`], the batch's room waited for as `wait` says of what it holds, which that
    /// spends: what became of it.
    pub fn flush_within<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        wait: &mut BatchWait,
    ) -> WindowSent
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        state.lost = false;
        let blocks = state.blocks();
        let kept = state.flush(&mut io, wait);
        if W::TELLS_LOSS && state.take_lost() {
            WindowSent::lost(blocks)
        } else if kept {
            WindowSent::kept(blocks)
        } else {
            WindowSent::WHOLE
        }
    }

    /// Whether the peer is still to be told of a chain that ended before its last fragment with no
    /// stop.
    #[cfg(wz_tells_cut)]
    pub fn owes_cut_end(&self) -> bool {
        self.state.broken != 0
    }

    /// Tell the peer of each such chain of the conduit `priority`, without waiting, where nothing
    /// stands before it: a batch the place holds goes first, and a chain kept for its sender
    /// (`KeptChain`) goes on when that sender comes back. Whether it is still owed.
    #[cfg(wz_tells_cut)]
    pub fn tell_cut_end<W: PlaceWire + ?Sized>(&mut self, wire: &W, priority: Priority) -> bool
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        if state.broken != 0 && state.kept.is_none() && state.len == 0 {
            state.lost = false;
            for reliable in [false, true] {
                // The one told before may be kept, and the batch is its.
                if !state.held() {
                    state.tell_end(&mut io, Lane { priority, reliable }, true);
                }
            }
        }
        state.broken != 0
    }

    /// Offer the kept datagram to the socket again, without waiting: whether it is still
    /// refused. A datagram the socket took, or lost, is let go.
    #[cfg(wz_place_keeps)]
    pub fn offer_held<W: PlaceWire + ?Sized>(&mut self, wire: &W) -> bool
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        state.offer_held(&mut io)
    }

    /// Keep no batch the link refused: the batches of a group, which no walk offers again. One whose
    /// messages were answered as sent stays open instead ([`Self::flush_within`]), and one of its
    /// sender's message alone is that sender's to offer again.
    #[cfg(wz_group_keeps_none)]
    pub(crate) fn keeps_none(&mut self) {
        self.state.keeps_refused = false;
    }

    /// Offer `datagram`, a transport message no frame carries (the group's JOIN, its Close), to
    /// the socket now, behind what the batch holds, which leaves first as [`Self::flush_within`]
    /// sends it (@ `// Send batch if needed`), and is not sent before a batch still kept: whether the
    /// socket took it. Nothing is kept of it. It rides the
    /// control conduit's reliable channel, as a transport message is no network message's. A
    /// compressing group sends it in a batch of its own, the `BatchHeader` in front, as upstream's
    /// group link writes every transport message through a batch
    /// (`io/zenoh-transport/src/multicast/link.rs` @ `let mut batch = WBatch::new(self.inner.config.batch);`):
    /// a member of the group drops a datagram without one.
    pub fn send_unframed<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        datagram: &[u8],
        wait: &mut BatchWait,
    ) -> bool
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        state.send_unframed(&mut io, datagram, wait)
    }

    /// Whether the place holds a batch open for the messages after it.
    #[cfg(any(all(feature = "app-link", wz_bands_share_ring), wz_counts_own_frames))]
    pub(crate) fn holds_batch(&self) -> bool {
        self.state.len != 0
    }

    /// Whether the batch window is open.
    pub fn windowed(&self) -> bool {
        self.state.windowed()
    }

    /// What it keeps of its batch, and its lender, `wire` and its numbers as its body reaches them.
    fn io<'s, W: PlaceWire + ?Sized>(
        &'s mut self,
        wire: &'s W,
    ) -> (&'s mut PlaceState, IoOf<'s, L, W, [[Sn; 2]; C]>) {
        let Self { lend, sns, state } = self;
        (state, IoOf { lend, wire, sns })
    }
}

impl PlaceState {
    /// Whether the batch window is open.
    fn windowed(&self) -> bool {
        #[cfg(feature = "transport-batching")]
        {
            self.window
        }
        #[cfg(not(feature = "transport-batching"))]
        {
            false
        }
    }

    /// Whether the batch is a datagram the socket refused, kept for the next write: never in a
    /// build whose places keep nothing.
    fn held(&self) -> bool {
        #[cfg(wz_place_keeps)]
        {
            self.held
        }
        #[cfg(not(wz_place_keeps))]
        {
            false
        }
    }

    /// Let go of what the batch holds, and of the lender's bytes with it.
    fn discard<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) {
        if self.claimed {
            io.lend.release(io.wire);
        }
        self.lose_batch();
    }

    /// Whether the link failed a batch since the last reading.
    #[inline(always)]
    fn take_lost(&mut self) -> bool {
        // A push whose batch went out writes nothing here.
        let lost = self.lost;
        if lost {
            self.lost = false;
        }
        lost
    }

    /// The link failed a batch: recorded for the push or the flush that sent it where `io`'s wire
    /// tells its sender so ([`PlaceWire::TELLS_LOSS`]), and nowhere else.
    #[inline(always)]
    fn lose<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(&mut self, io: &IoOf<'_, L, W, S>) {
        if io.tells_loss() {
            self.lost = true;
        }
    }

    /// Forget what the batch holds.
    fn lose_batch(&mut self) {
        self.emptied();
        #[cfg(all(
            feature = "tx-fragment-credit",
            wz_place_keeps,
            all(
                feature = "transport-fragmentation",
                any(feature = "transport-tx-lend", feature = "alloc")
            ),
            wz_data_send
        ))]
        {
            self.stop = None;
        }
        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        {
            self.broken = 0;
        }
        #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
        {
            self.kept = None;
        }
        // Counted by who lets go of it, where its link's end tells what never left
        // (`SendPlace::lose_batch_with_link`).
        #[cfg(wz_place_loss)]
        {
            self.loss = BatchLoss::default();
            self.messages = 0;
        }
    }

    /// [`SendPlace::flush_within`]: whether the batch is open still.
    fn flush<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        wait: &mut BatchWait,
    ) -> bool {
        let mut until = wait.until(self.blocks(), io.wire.waits_for_room());
        #[cfg(wz_place_keeps)]
        if self.held() && !until.comes_back {
            let _ = self.offer_held(io);
            return false;
        }
        // Its caller's to wait for and give up from here on.
        #[cfg(wz_place_keeps)]
        let held = core::mem::take(&mut self.held);
        let may_us = until.wait_us;
        let sent = self.send_answered(io, &mut until);
        #[cfg(wz_place_keeps)]
        if held && !self.held {
            self.pay_stop(io);
        }
        wait.spent_us = wait
            .spent_us
            .saturating_add(may_us.saturating_sub(until.wait_us));
        sent == Batched::Kept
    }

    /// Whether the batch holds a message that may not be dropped.
    fn blocks(&self) -> bool {
        #[cfg(feature = "transport-batching")]
        {
            self.blocks
        }
        #[cfg(not(feature = "transport-batching"))]
        {
            false
        }
    }

    /// [`SendPlace::offer_held`].
    // Out of line in every build that keeps: the flush, the walk of the kept batches and the room
    // behind a kept batch each offer it again, and one copy serves the three.
    #[cfg(wz_place_keeps)]
    #[inline(never)]
    fn offer_held<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) -> bool {
        if !self.held() {
            return false;
        }
        match self.offer_batch(io, true) {
            PlaceOffer::Full => true,
            offered => {
                self.settle(io, offered, 0);
                self.lose_given_up(io, offered.let_go_for_room());
                self.pay_stop(io);
                self.held()
            }
        }
    }

    /// Send the stop fragment owed behind the kept datagram, which has just left.
    #[cfg(wz_place_keeps)]
    fn pay_stop<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) {
        #[cfg(all(
            feature = "tx-fragment-credit",
            all(
                feature = "transport-fragmentation",
                any(feature = "transport-tx-lend", feature = "alloc")
            ),
            wz_data_send
        ))]
        if let Some(lane) = self.stop.take() {
            self.tell_end(io, lane, false);
        }
        #[cfg(not(all(
            feature = "tx-fragment-credit",
            all(
                feature = "transport-fragmentation",
                any(feature = "transport-tx-lend", feature = "alloc")
            ),
            wz_data_send
        )))]
        let _ = io;
    }

    /// [`SendPlace::send_unframed`].
    fn send_unframed<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        datagram: &[u8],
        wait: &mut BatchWait,
    ) -> bool {
        if self.flush(io, wait) || self.held() {
            return false;
        }
        #[cfg(feature = "transport-compression")]
        if self.limits.compresses {
            let batch = crate::compression::compress_batch(datagram);
            return io.wire.offer(&batch, Priority::Control, true) == PlaceOffer::Sent;
        }
        io.wire.offer(datagram, Priority::Control, true) == PlaceOffer::Sent
    }

    /// Tell `wire` what the batch it is offered next carries ([`PlaceWire::carries`]).
    // Out of line: read in the send's own body, what the loss of the batch is settled by is kept
    // across the send in its frame.
    #[cfg(feature = "link-loss-count")]
    #[inline(never)]
    fn tell_carried<W: PlaceWire + ?Sized>(&self, wire: &W) {
        wire.carries(self.loss.carries(self.messages, self.lane.priority));
    }

    /// Offer the batch to the socket as it is written, or as the group's compression wraps it:
    /// the claim on the lender's bytes ends unless the socket has no room for it. One the place
    /// `keeps` where there is none is asked for so ([`BatchLend::offer_kept`]).
    fn offer_batch<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        keeps: bool,
    ) -> PlaceOffer {
        #[cfg(not(any(feature = "transport-batching", wz_place_keeps)))]
        let _ = keeps;
        // Ahead of the lane, which the frame would keep across the call.
        #[cfg(feature = "link-loss-count")]
        self.tell_carried(io.wire);
        let lane = self.lane;
        #[cfg(feature = "transport-compression")]
        if self.limits.compresses {
            let batch = crate::compression::compress_batch(io.lend.written(self.len));
            #[cfg(any(feature = "transport-batching", wz_place_keeps))]
            let offered = if keeps {
                io.wire.offer_kept(&batch, lane.priority, lane.reliable)
            } else {
                io.wire.offer(&batch, lane.priority, lane.reliable)
            };
            #[cfg(not(any(feature = "transport-batching", wz_place_keeps)))]
            let offered = io.wire.offer(&batch, lane.priority, lane.reliable);
            if offered != PlaceOffer::Full {
                io.lend.release(io.wire);
            }
            return offered;
        }
        #[cfg(any(feature = "transport-batching", wz_place_keeps))]
        let offered = io
            .lend
            .offer_as(io.wire, self.len, (lane.priority, lane.reliable), keeps);
        #[cfg(not(any(feature = "transport-batching", wz_place_keeps)))]
        let offered = io
            .lend
            .offer(io.wire, self.len, lane.priority, lane.reliable);
        offered
    }

    /// Send the batch (@ `static z_result_t _z_transport_tx_flush_buffer(`): a socket with no
    /// room keeps it where the place holds, and is otherwise waited on until it takes it, as long as
    /// `until` says, where the sender may wait, or the session ends: zenoh-pico's send waits
    /// in its socket's write, for good where that takes nothing. One given up for want of room
    /// the push that sent it answers so (`Self::pushed`), as zenoh-pico's send answers the write its
    /// socket refused (@ `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`).
    /// Where the batch holds the message of the push that sends it (`own`, how many its body lays
    /// out, zero where the batch holds none of its), that is left out of what its loss loses
    /// (`BatchLoss::answered`).
    ///
    /// A message answered as sent that the batch holds beside those is no one's to offer again, so
    /// only a send whose wait is spent and that gives up (`BatchUntil::gives_up`) lets the batch go
    /// with it; any other leaves it open as it was ([`Batched::Kept`]).
    // Out of line: a push, a chain and a flush each send the batch from places of their own, and
    // the hand-over inlined at each of them cost more than the call.
    #[inline(never)]
    fn send_batch<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        mut until: Option<&mut BatchUntil>,
        own: u32,
    ) -> Batched {
        if self.len == 0 || self.held() {
            return Batched::Done;
        }
        // Across the offer this frame keeps the four it was handed: what is read off them is read
        // again past it, since every word kept lies under every send of the library.
        loop {
            let ahead = self.holds_ahead(own);
            let wait = until.as_deref().copied().unwrap_or(BatchUntil::now());
            // The message alone in its batch asked for the room of it, and waits as that let it.
            if ahead {
                let _ = io.wire.let_wait(wait.wait_us);
            }
            let keeps = ahead && wait.keeps(io.wire.offers_wait());
            #[cfg(wz_place_keeps)]
            let keeps = keeps || (self.keeps_refused && !(ahead && wait.ends()));
            let offered = self.offer_batch(io, keeps);
            // A build that counts no loss settles a frame that went out in as few steps.
            if cfg!(wz_place_loss)
                && offered == PlaceOffer::Sent
                && self.holds == Holds::Frame
                && !self.holds_ahead(own)
            {
                self.frame_sent(io);
                return Batched::Done;
            }
            if let Some(sent) = self.answered(io, until.as_deref_mut(), offered, own) {
                return sent;
            }
        }
    }

    /// What a send of the batch made of it, whose wire answered `offered`; `None` to offer it once
    /// more, its room waited for or the last of `until` spent in the offer.
    // Out of line where a frame that went out is settled apart: what the rest are settled and waited for
    // by lies in no frame a batch is offered from.
    #[cfg_attr(wz_place_loss, inline(never))]
    fn answered<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        until: Option<&mut BatchUntil>,
        offered: PlaceOffer,
        own: u32,
    ) -> Option<Batched> {
        let mut now = BatchUntil::now();
        let until = until.unwrap_or(&mut now);
        let ahead = self.holds_ahead(own);
        let may_keep = ahead && until.keeps(io.wire.offers_wait());
        if ahead {
            if let Some(left_us) = io.wire.let_wait(0) {
                until.wait_us = left_us;
            }
        }
        if offered == PlaceOffer::Full {
            #[cfg(wz_place_keeps)]
            if self.keeps_refused && !(ahead && until.ends()) {
                self.held = true;
                self.awaited = ahead && until.comes_back;
                return Some(match self.awaited {
                    true => Batched::Kept,
                    false => Batched::Done,
                });
            }
            // A kept batch may find no room whatever a plain offer of the lender answers.
            let full = L::OFFERS_FULL || may_keep;
            let ended = full && io.wire.ended();
            if full && until.wait_us != 0 && !ended {
                until.wait_us = waited_for_room(io.wire, until.wait_us);
                return None;
            }
            if may_keep && !until.gives_up {
                return Some(Batched::Kept);
            }
            if may_keep && !ended {
                // Its wait went by in the offer: offered once more, it is given up there.
                until.wait_us = 0;
                return None;
            }
        }
        Some(self.done_with(io, offered, own))
    }

    /// A batch its wire answered `offered`, `own` of its messages those of the push that sent it, is
    /// done with, given up for want of room or not.
    fn done_with<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        offered: PlaceOffer,
        own: u32,
    ) -> Batched {
        let given_up = (L::OFFERS_FULL || W::LETS_GO)
            && offered != PlaceOffer::Sent
            && self.gives_up(io, offered, own);
        self.settle(io, offered, if given_up { 0 } else { own });
        if given_up {
            Batched::GivenUp
        } else {
            Batched::Done
        }
    }

    /// Whether the batch a push sends, `own` of its messages that push's, holds one that was answered as
    /// sent before it. A flush sends none of its own.
    #[inline(always)]
    fn holds_ahead(&self, own: u32) -> bool {
        own == 0 || self.holds_beside(own)
    }

    /// Whether the batch holds a message beside `own` of a push that sends it.
    fn holds_beside(&self, own: u32) -> bool {
        #[cfg(feature = "transport-batching")]
        {
            self.messages > own
        }
        #[cfg(not(feature = "transport-batching"))]
        {
            let _ = own;
            false
        }
    }

    /// Whether a batch `offered`, which its wire did not send, was given up for want of room. The
    /// `own` messages of the push that sent it are then left out of its loss
    /// (`BatchLoss::answered`), and its wire told of those answered as sent ahead of them.
    // Out of line: asked in the way of a batch its wire takes, it cost each of them.
    #[cold]
    #[inline(never)]
    fn gives_up<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &IoOf<'_, L, W, S>,
        offered: PlaceOffer,
        own: u32,
    ) -> bool {
        let given_up = offered.given_up();
        if given_up && own != 0 {
            #[cfg(feature = "transport-batching")]
            if self.messages > own {
                self.tell_ahead(io);
            }
            #[cfg(all(wz_place_loss, wz_data_send))]
            {
                self.messages = self.loss.answered(self.messages, own);
            }
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = io;
        given_up
    }

    /// [`Self::send_batch`] of a batch whose messages were answered as sent, none of them its
    /// sender's: one given up is lost as `Self::lose_given_up` says.
    fn send_answered<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        until: &mut BatchUntil,
    ) -> Batched {
        let sent = self.send_batch(io, Some(until), 0);
        self.lose_given_up(io, sent == Batched::GivenUp);
        sent
    }

    /// A batch whose messages were answered as sent was given up where `given_up`: its sender could
    /// offer again a message of its own alone, so where its wire says so
    /// (`PlaceWire::loses_let_go`) the batch is lost as one the link failed is, and the flush that
    /// sent it tells the loss. A push that sent it is refused for want of room (`Self::push_within`).
    #[inline(always)]
    fn lose_given_up<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &IoOf<'_, L, W, S>,
        given_up: bool,
    ) {
        if ROOM_LET_GO && given_up && io.wire.loses_let_go() {
            self.lose(io);
        }
    }

    /// Tell the wire of a batch given up that held messages answered as sent
    /// ([`PlaceWire::lost_ahead`]).
    #[cfg(feature = "transport-batching")]
    #[inline(always)]
    fn tell_ahead<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(&self, io: &IoOf<'_, L, W, S>) {
        if ROOM_LET_GO && io.wire.loses_let_go() {
            io.wire.lost_ahead();
        }
    }

    /// The batch of `lane`, whose frame of `len` bytes holds `messages`, `own` of them the push's
    /// that sent it, was done with as `offered` says: the
    /// messages that loses are told its wire as lost, and, of a batch given up for want of room
    /// ([`PlaceOffer::NoRoom`]), charged to it as dropped, each once.
    #[cfg(wz_place_loss)]
    fn settle_loss<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &IoOf<'_, L, W, S>,
        lane: Lane,
        offered: PlaceOffer,
        (messages, own, len): (u32, u32, usize),
    ) {
        let all = self.loss.settled(offered == PlaceOffer::Sent, messages);
        if all == 0 {
            return;
        }
        #[cfg(feature = "link-loss-count")]
        io.wire.lost_messages(
            LostMessages {
                all,
                own: own.min(all),
                bytes: len,
                #[cfg(feature = "link-loss-detail")]
                framed_data: self.loss.data,
            },
            lane.priority,
            lane.reliable,
        );
        #[cfg(not(feature = "link-loss-count"))]
        let _ = (lane, own, len);
        #[cfg(feature = "transport-stats")]
        if offered.let_go_for_room() {
            io.wire.dropped_for_room(all);
        }
    }

    /// The link took the batch: its frame or fragment takes its number here and nowhere sooner, so what was given up or failed before it had none, and its peer is shown no
    /// gap for what its sender was told of (RFC 3758, section 4.1: what is given up before it is
    /// numbered never takes a number).
    ///
    /// A frame's is its lane's next ([`Holds::Frame`]).
    #[inline(always)]
    fn left<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(&mut self, io: &mut IoOf<'_, L, W, S>) {
        #[cfg(all(
            feature = "transport-fragmentation",
            any(feature = "transport-tx-lend", feature = "alloc"),
            wz_data_send
        ))]
        if self.holds != Holds::Frame {
            self.fragment_left(io);
            return;
        }
        if self.holds == Holds::Frame {
            Self::frame_left(io, self.lane);
        }
    }

    /// The link took the batch, which is a frame, as nearly every one is: `Self::settle` of it. No
    /// message is lost with it, and none of a chain is told: the record of the batch's fragment is
    /// taken as its frame opens (`Self::opened`).
    #[inline(always)]
    fn frame_sent<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) {
        #[cfg(wz_place_loss)]
        {
            debug_assert_eq!(self.loss.chain.0 & ChainLoss::FRAGMENT, 0);
            self.messages = 0;
        }
        Self::frame_left(io, self.lane);
        self.emptied();
    }

    /// The batch holds nothing.
    #[inline(always)]
    fn emptied(&mut self) {
        self.claimed = false;
        self.len = 0;
        self.holds = Holds::Nothing;
        #[cfg(wz_place_keeps)]
        {
            self.held = false;
        }
    }

    /// A frame of `lane` takes the lane's next number.
    #[inline(always)]
    fn frame_left<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        io: &mut IoOf<'_, L, W, S>,
        Lane { priority, reliable }: Lane,
    ) {
        let ring = io.sns.ring();
        let _ = io.sns.mint_on(priority, reliable, ring);
    }

    /// The fragment the batch holds, where it holds one, takes its number, which may be one past its
    /// lane's next, the one left out before the end of a chain that was cut (`Self::tell_end`). With
    /// it goes what the peer holds of a chain on the channel.
    // Out of line: nearly every batch is a frame, whose send reads none of this.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    #[inline(never)]
    fn fragment_left<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) {
        let Lane { priority, reliable } = self.lane;
        let channel = io.sns.channel(priority, reliable);
        match self.holds {
            Holds::Nothing | Holds::Frame => return,
            Holds::Part => self.broken |= channel,
            Holds::End => self.broken &= !channel,
        }
        io.sns.take(priority, reliable, self.sn);
    }

    /// The link did not take `len` bytes offered it, as `offered` says: a failed send is told to the
    /// push or the flush that made it, the bytes are given up, and a claim still on them ends.
    // Out of line: a batch its link took, which nearly every one is, is settled past one test of
    // what the link answered.
    #[cold]
    #[inline(never)]
    fn stayed<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        offered: PlaceOffer,
        len: usize,
    ) {
        if matches!(offered, PlaceOffer::Failed | PlaceOffer::Closed) {
            self.lose(io);
        }
        io.wire.gave_up(len);
        if offered == PlaceOffer::Full {
            io.lend.release(io.wire);
        }
    }

    /// The batch is done with as `offered` says, and the buffer empty again: a datagram the
    /// socket did not take is given up, and one the link failed is told to the push or the flush
    /// that sent it (`Self::pushed`). The wire's holder, which saw the stack fail it, counts
    /// it lost where readers that send nothing read it. A datagram the socket had no room for is
    /// still claimed, and the claim goes with it. `own` of its messages are the push's that sent it.
    fn settle<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        offered: PlaceOffer,
        own: u32,
    ) {
        #[cfg(wz_place_loss)]
        {
            let messages = core::mem::take(&mut self.messages);
            let lane = self.lane;
            self.settle_loss(io, lane, offered, (messages, own, self.len));
        }
        #[cfg(not(wz_place_loss))]
        let _ = own;
        if offered == PlaceOffer::Sent {
            self.left(io);
        } else {
            self.stayed(io, offered, self.len);
        }
        self.emptied();
    }
}

#[cfg(wz_data_send)]
impl<L: BatchBytes, const C: usize> SendPlace<L, C> {
    /// Send what a window answered as one left open (`PlaceState::send_told`): what became of it, as a
    /// push of all of it at once would be answered.
    #[cfg(wz_told_window)]
    pub(crate) fn flush_told<W: PlaceWire + ?Sized>(&mut self, wire: &W) -> PushOutcome
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        state.lost = false;
        let sent = state.send_told(&mut io);
        state.pushed(&io, sent)
    }

    /// Write `body`, a network message of `message`'s lane, into the batch, and send the batch
    /// unless the window holds it, its room waited for as the sender's `tx_queue` says.
    ///
    /// Answers [`PushOutcome::Pushed`] once the message is written and its datagram sent, kept or
    /// left open in the window, [`PushOutcome::Lost`] where the link failed a datagram the push
    /// handed it, [`PushOutcome::Congested`] where a kept datagram still had no room within the
    /// message's wait, so nothing of it was written, or where the place gave up the message's own
    /// datagram for want of room, no number taken either way, and [`PushOutcome::Refused`] where its
    /// codec refused it, or it is past the batch in a build that cuts no chain.
    ///
    /// # Errors
    ///
    /// A chain its wire does not admit, refused before a fragment of it leaves, or one cut where
    /// the budget of its fragments ran out (`tx-fragment-credit`).
    pub fn push<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        message: PlaceMessage,
        body: WireWriter<'_>,
        tx_queue: &crate::session_init_params::TxQueueConf,
    ) -> Result<PushOutcome, SendWireError>
    where
        L: BatchLend<W>,
    {
        let mut deadline = PushDeadline::new(message.droppable, tx_queue);
        let ride = self.state.own_ride();
        self.push_riding(wire, message, body, ride, &mut deadline)
    }

    /// [`Self::push`] riding as its sender decides (`ride`), within the sender's `deadline`, which
    /// the push spends where it lies: a transport whose batch windows are its sessions' and whose
    /// senders may hold the link's room.
    ///
    /// # Errors
    ///
    /// As [`Self::push`]'s, and a link whose writer went, before anything of the message is
    /// written or numbered.
    pub fn push_riding<W: PlaceWire + ?Sized, D: SenderDeadline>(
        &mut self,
        wire: &W,
        message: PlaceMessage,
        body: WireWriter<'_>,
        ride: PlaceRide,
        deadline: &mut D,
    ) -> Result<PushOutcome, SendWireError>
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        if W::KEEPS_CHAINS {
            state.push_within::<true, _, _, _, _>(&mut io, message, body, ride, deadline)
        } else {
            state.push_within::<false, _, _, _, _>(&mut io, message, body, ride, deadline)
        }
    }

    /// Write `body`, a network message of the lean transport, as a batch of its own and send it,
    /// within `deadline`: no frame carries it and no message joins it, as upstream's lean link
    /// writes each message as one unit (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @
    /// `pub(crate) async fn send_with_link(`). It waits for room as a frame does, and a batch its
    /// link has no room to begin yet is kept as a frame's is, where the place keeps one.
    /// `reserved` says the sender holds the link's room for it.
    ///
    /// # Errors
    ///
    /// As [`Self::push_riding`]'s.
    #[cfg(feature = "transport-lowlatency")]
    pub fn push_lean<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        message: PlaceMessage,
        body: WireWriter<'_>,
        reserved: bool,
        deadline: &mut PushDeadline,
    ) -> Result<PushOutcome, SendWireError>
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        state.push_lean(&mut io, message, body, reserved, deadline)
    }

    /// Lay `ahead`, a message no frame carries, at the front of a batch of its own on the lane of
    /// `priority` and `reliable`, for the next push on that lane to open its frame behind
    /// (`PlaceState::push_behind`): one datagram carries both, so a node hears either with the other.
    /// Whether it lies there: not before what the place holds or keeps, nor where its link has no room
    /// now, where that push goes as with nothing laid.
    #[cfg(wz_lays_ahead)]
    pub(crate) fn lay_ahead<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        priority: Priority,
        reliable: bool,
        ahead: &[u8],
    ) -> bool
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        let lane = Lane {
            priority: state.limits.conduit_of(priority),
            reliable,
        };
        state.lay_ahead(&mut io, lane, ahead)
    }

    /// Whether the batch holds nothing.
    #[cfg(wz_lays_ahead)]
    pub(crate) fn is_empty(&self) -> bool {
        self.state.len == 0
    }

    /// Take back what [`Self::lay_ahead`] laid where no push opened its frame behind it.
    #[cfg(wz_lays_ahead)]
    pub(crate) fn take_back_ahead<W: PlaceWire + ?Sized>(&mut self, wire: &W)
    where
        L: BatchLend<W>,
    {
        let (state, mut io) = self.io(wire);
        if state.lies_ahead() {
            state.take_back_ahead(&mut io);
        }
    }

    /// [`Self::push`] with no wait for room, whatever `tx_queue` gives the message: what a group
    /// sends from inside the wait its senders wait with (a reply its dispatch answers), which a
    /// full socket drops at once.
    ///
    /// # Errors
    ///
    /// As [`Self::push`]'s.
    pub fn push_at_once<W: PlaceWire + ?Sized>(
        &mut self,
        wire: &W,
        message: PlaceMessage,
        body: WireWriter<'_>,
        tx_queue: &crate::session_init_params::TxQueueConf,
    ) -> Result<PushOutcome, SendWireError>
    where
        L: BatchLend<W>,
    {
        let at_once = crate::session_init_params::TxQueueConf {
            wait_before_drop_us: 0,
            max_wait_before_drop_fragments_us: 0,
            wait_before_close_us: 0,
            no_progress_us: None,
            ..*tx_queue
        };
        let ride = self.state.own_ride();
        self.push_riding(
            wire,
            message,
            body,
            ride,
            &mut PushDeadline::new(message.droppable, &at_once),
        )
    }
}

#[cfg(wz_data_send)]
impl PlaceState {
    /// How a message the place's own window decides rides: in the window while it is open, and
    /// with no room held.
    fn own_ride(&self) -> PlaceRide {
        PlaceRide {
            in_window: self.windowed(),
            reserved: false,
        }
    }

    /// [`SendPlace::lay_ahead`].
    #[cfg(wz_lays_ahead)]
    fn lay_ahead<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        ahead: &[u8],
    ) -> bool {
        #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
        if self.kept.is_some() {
            return false;
        }
        // Waited for by the push, as its message may be.
        let ask = RoomAsk::AtOnce { droppable: true };
        // The bytes of a whole batch: how long the message behind it is, is not known yet, and a lender
        // bounds a frame's by a message's.
        if self.len != 0
            || self.held()
            || self.claim(io, lane, BatchKind::Batch, ask) != Reserved::Claimed
        {
            return false;
        }
        let laid = self.write_at(io, 0, |out| {
            out.bytes(ahead);
            Ok(())
        });
        let Ok(len) = laid else {
            self.release(io);
            return false;
        };
        self.len = len;
        self.lane = lane;
        true
    }

    /// Whether the batch is what [`Self::lay_ahead`] laid, and nothing else: no frame or fragment, and
    /// no datagram kept.
    #[cfg(wz_lays_ahead)]
    fn lies_ahead(&self) -> bool {
        self.len != 0 && self.holds == Holds::Nothing && !self.held()
    }

    /// Let go of what [`Self::lay_ahead`] laid, and of the lender's bytes with it.
    #[cfg(wz_lays_ahead)]
    fn take_back_ahead<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) {
        self.len = 0;
        self.release(io);
    }

    /// Open a frame of `lane` with `body`, which rides it as `rides` says, behind what
    /// [`Self::lay_ahead`] laid. `false` where the two are not of one lane or do not fit one batch, or the
    /// codec refuses the message: what was laid is let go of, and the push goes as with nothing laid.
    // Out of line: a push finds something laid only near a JOIN.
    #[cfg(wz_lays_ahead)]
    #[cold]
    #[inline(never)]
    fn push_behind<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        rides: Rides,
        body: WireWriter<'_>,
    ) -> bool {
        let at = self.len;
        let head = FrameHead {
            lane,
            sn: io.sns.next(lane.priority, lane.reliable),
        };
        let written = if self.lane == lane && self.claim_holds(io) {
            self.write_message(io, at, Some(head), body).ok()
        } else {
            None
        };
        let Some(written) = written else {
            // Nothing its sender said was lost with it.
            self.lost = false;
            self.take_back_ahead(io);
            return false;
        };
        self.len = at.saturating_add(written);
        self.holds = Holds::Frame;
        self.opened(rides);
        #[cfg(any(not(wz_ring_place), test))]
        io.lend.began();
        true
    }

    /// Send the batch of a window answered as one (`PushDeadline::rides_told`), waiting for nothing.
    /// Every message of it is its one sender's, who says it again where the link has no room for the
    /// batch: none is lost then, the batch given up.
    #[cfg(wz_told_window)]
    fn send_told<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) -> Batched {
        self.send_batch(io, None, self.messages)
    }

    /// [`Self::send_batch`] by a push of `deadline`, whose own message is of the batch or behind it,
    /// its room waited for as that says ([`BatchWait::of_push`]). The push has one deadline, whichever of
    /// the two waited.
    // Out of line: a batch in front of a message is sent from here and one a message filled too.
    #[inline(never)]
    fn send_within<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        deadline: &mut PushDeadline,
        own: u32,
        parks: bool,
    ) -> Batched {
        let waits = io.wire.waits_for_room();
        #[cfg(feature = "transport-batching")]
        let gives_up = deadline.gives_up_batch(waits, self.blocks);
        #[cfg(not(feature = "transport-batching"))]
        let gives_up = true;
        let may_us = if waits { deadline.left_us() } else { 0 };
        let mut until = BatchUntil {
            wait_us: may_us,
            gives_up,
            #[cfg(wz_place_keeps)]
            comes_back: !waits,
        };
        #[cfg(any(wz_link_parks, test))]
        if parks {
            let sent = self.park_batch(io, &mut until);
            deadline.spend(may_us.saturating_sub(until.wait_us));
            return sent;
        }
        #[cfg(not(any(wz_link_parks, test)))]
        let _ = parks;
        let sent = self.send_batch(io, Some(&mut until), own);
        deadline.spend(may_us.saturating_sub(until.wait_us));
        sent
    }

    /// [`Self::send_batch`] of a batch a window filled, which the lender's link may leave in its
    /// ring for the batches behind it (`BatchLend::offer_parked`), so the batches of a window
    /// leave together; a link with no room for it now leaves it to the send.
    #[cfg(any(wz_link_parks, test))]
    fn park_batch<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        until: &mut BatchUntil,
    ) -> Batched {
        if self.len == 0 || self.held() {
            return Batched::Done;
        }
        #[cfg(feature = "transport-compression")]
        if self.limits.compresses {
            return self.send_answered(io, until);
        }
        let lane = self.lane;
        // The offer waits for nothing: a link that writes in it would else spend the wait the last
        // message to ask for room left it, past this push's own deadline. One with no room
        // answers Full, and the send below waits as this push may.
        let _ = io.wire.let_wait(0);
        let offered = io
            .lend
            .offer_parked(io.wire, self.len, lane.priority, lane.reliable);
        if offered == PlaceOffer::Full {
            // Asked again at once, the link would answer the same.
            if until.wait_us == 0 && !until.gives_up {
                return Batched::Kept;
            }
            return self.send_answered(io, until);
        }
        self.settle(io, offered, 0);
        let given_up = offered.let_go_for_room();
        self.lose_given_up(io, given_up);
        if given_up {
            Batched::GivenUp
        } else {
            Batched::Done
        }
    }

    /// The one body of the pushes: `message` written as `ride` says, within `deadline`. `KEEPS` is
    /// the wire's [`PlaceWire::KEEPS_CHAINS`]: a wire that keeps none has senders that hold no
    /// promise of room and never come back, so neither is asked about. The deadline is made where a
    /// frame opens on a link that may be waited for or something kept is in front, and not by a
    /// message that joins the frame its lane holds open or opens one on a link that answers its room
    /// at once.
    fn push_within<
        const KEEPS: bool,
        L: BatchLend<W>,
        W: PlaceWire + ?Sized,
        S: Counts + ?Sized,
        D: SenderDeadline,
    >(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        message: PlaceMessage,
        body: WireWriter<'_>,
        ride: PlaceRide,
        deadline: &mut D,
    ) -> Result<PushOutcome, SendWireError> {
        self.lost = false;
        let lane = Lane {
            priority: self.limits.conduit_of(message.priority),
            reliable: message.reliable,
        };
        #[cfg(feature = "link-loss-detail")]
        self.loss.writes(&message);
        #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
        if KEEPS && self.kept.is_some() {
            if let Some(answer) = self.resume_chain(io, lane, ride, deadline.made(), body) {
                return answer;
            }
        }
        if !self.room(io, deadline) {
            return Ok(PushOutcome::Congested);
        }
        // A message of a window joins the frame its lane holds open with nothing a frame's opening
        // asks: no room of the link and no number.
        let at = self.len;
        let joined = if self.joins(lane, ride.in_window) && self.claim_holds(io) {
            match self.write_message(io, at, None, body) {
                Ok(written) => {
                    self.len = at.saturating_add(written);
                    #[cfg(any(feature = "transport-batching", wz_place_loss))]
                    {
                        // No batch holds messages enough to wrap the count.
                        self.messages = self.messages.wrapping_add(message.rides.messages());
                    }
                    #[cfg(feature = "link-loss-detail")]
                    self.loss.joined();
                    true
                }
                // The open frame has no room for it: the frame leaves, and the message opens one
                // of its own.
                Err(CodecError::BufferOverflow) => false,
                Err(error) => return Ok(PushOutcome::Refused(error)),
            }
        } else {
            false
        };
        // Both ways of a message into the batch end in one call of what follows its writing.
        if !joined {
            let answer =
                self.open_with::<KEEPS, _, _, _, _>(io, lane, message.rides, body, ride, deadline)?;
            if let Some(answer) = answer {
                return Ok(answer);
            }
        }
        let at = if joined { at } else { 0 };
        Ok(self.written(io, message, ride.in_window, at, deadline))
    }

    /// Open a frame of `lane` with `body`, which rides it as `rides` says, what the batch held sent ahead
    /// of it: `None` once it is written there, and otherwise the push's answer, of a message that went
    /// another way or that was not written.
    #[inline(always)]
    fn open_with<
        const KEEPS: bool,
        L: BatchLend<W>,
        W: PlaceWire + ?Sized,
        S: Counts + ?Sized,
        D: SenderDeadline,
    >(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        rides: Rides,
        body: WireWriter<'_>,
        ride: PlaceRide,
        deadline: &mut D,
    ) -> Result<Option<PushOutcome>, SendWireError> {
        let reserved = KEEPS && ride.reserved;
        #[cfg(wz_lays_ahead)]
        if self.lies_ahead() && self.push_behind(io, lane, rides, body) {
            return Ok(None);
        }
        // Nothing is open in front of most messages, so the batch is asked for before the call. A
        // batch the window filled may wait in its link's ring for the batches behind it.
        if self.len != 0 {
            #[cfg(wz_told_window)]
            let told = deadline.made().is_told().then(|| self.send_told(io));
            #[cfg(not(wz_told_window))]
            let told = None;
            let sent = match told {
                Some(sent) => sent,
                None => self.send_within(io, deadline.made(), 0, ride.in_window),
            };
            #[cfg(wz_bands_share_ring)]
            if ride.in_window {
                io.wire.filled(lane.priority);
            }
            // Behind the batch its socket had no room for the message is not written, as
            // zenoh-pico's is not behind the flush its socket refused: it found no room itself, and
            // is its sender's to offer again or to count. A batch given up is lost before it.
            if !sent.is_done() {
                self.lost = false;
                #[cfg(feature = "transport-batching")]
                if sent == Batched::GivenUp {
                    self.tell_ahead(io);
                }
                return Ok(Some(PushOutcome::Congested));
            }
            // The message goes no further than the batch its link failed, whose loss is its answer:
            // written all the same, it would be answered as failed and reach the peer
            // (`vendor/zenoh-pico/src/transport/common/tx.c` @
            // `_Z_RETURN_IF_ERR(_z_transport_tx_flush_buffer(ztc, peers));`).
            if io.tells_loss() && self.take_lost() {
                #[cfg(wz_place_loss)]
                {
                    self.loss.opened();
                    self.settle_loss(io, lane, PlaceOffer::Failed, {
                        let own = rides.messages();
                        (own, own, 0)
                    });
                }
                return Ok(Some(PushOutcome::Lost));
            }
            // The frame a turn is of left.
            #[cfg(wz_told_window)]
            if deadline.made().rides_turn() {
                return Ok(Some(PushOutcome::Congested));
            }
            if !self.room(io, deadline) {
                return Ok(Some(PushOutcome::Congested));
            }
        }
        // A frame sent whole, outside a window and with no room its sender holds, leaves in this
        // call: written and handed over in one call of the lender where it has one.
        #[cfg(wz_whole_frames)]
        let room_asked = if ride.in_window || reserved {
            false
        } else {
            match self.push_whole(io, lane, rides, body, deadline.made()) {
                core::ops::ControlFlow::Break(answer) => return answer.map(Some),
                core::ops::ControlFlow::Continue(room_asked) => room_asked,
            }
        };
        #[cfg(not(wz_whole_frames))]
        let room_asked = false;
        // The frame's link is asked for its room with the bytes, before the frame is numbered,
        // unless the sender holds it or it was asked already; a link whose writer went takes
        // nothing more.
        let kind = if ride.in_window {
            BatchKind::Batch
        } else {
            BatchKind::Frame
        };
        let ask = if reserved || room_asked {
            RoomAsk::not_with_bytes(reserved)
        } else if io.wire.waits_for_room() {
            RoomAsk::Within(deadline.made())
        } else {
            RoomAsk::AtOnce {
                droppable: deadline.droppable(),
            }
        };
        if let Err(answer) = claim_answer(self.claim(io, lane, kind, ask), io) {
            return answer.map(Some);
        }
        let head = FrameHead {
            lane,
            sn: io.sns.next(lane.priority, lane.reliable),
        };
        match self.write_message(io, 0, Some(head), body) {
            Ok(written) => {
                self.len = written;
                self.holds = Holds::Frame;
                self.lane = lane;
                self.opened(rides);
                #[cfg(any(not(wz_ring_place), test))]
                io.lend.began();
                Ok(None)
            }
            // The chain's first fragment is written in the bytes the frame was claimed, where they
            // hold a whole batch, so it asks its link for none of its own. Bytes that end before
            // the batch does say nothing of whether the message fits one, so it is not cut there.
            Err(CodecError::BufferOverflow) => {
                if !self.spans_batch(io) {
                    self.release(io);
                    return io.lend.fell_short(io.wire).map(Some);
                }
                let chained = self.chain::<KEEPS, _, _, _>(io, lane, deadline.made(), body);
                #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
                if KEEPS
                    && self
                        .kept
                        .is_some_and(|kept| kept.sender & MANY_MESSAGES != 0)
                {
                    self.digest = message_digest(body);
                }
                #[cfg(wz_bands_share_ring)]
                if ride.in_window {
                    io.wire.filled(lane.priority);
                }
                chained.map(Some)
            }
            Err(error) => {
                self.release(io);
                Ok(Some(PushOutcome::Refused(error)))
            }
        }
    }

    /// A frame sent whole of `body` on `lane`, written and handed over in one call of the lender
    /// (`BatchLend::send_whole`), numbered with the lane's next number, which it takes once the
    /// link took it, and counted as a frame sent through a claim is. The answer of the push
    /// where the lender settled it; where it sends the frame through a claim instead, whether the
    /// link already answered that it has the frame's room.
    #[cfg(wz_whole_frames)]
    fn push_whole<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        rides: Rides,
        body: WireWriter<'_>,
        deadline: &mut PushDeadline,
    ) -> core::ops::ControlFlow<Result<PushOutcome, SendWireError>, bool> {
        use core::ops::ControlFlow::{Break, Continue};
        // A compressed batch is copied out of its bytes before it leaves (`Self::offer_batch`).
        #[cfg(feature = "transport-compression")]
        if self.limits.compresses {
            return Continue(false);
        }
        let head = FrameHead {
            lane,
            sn: io.sns.next(lane.priority, lane.reliable),
        };
        let want = self.batch(io);
        #[cfg(feature = "link-loss-count")]
        {
            let carried = crate::link::Carried::messages(rides.messages());
            #[cfg(feature = "link-loss-detail")]
            let carried = carried.of_data(u32::from(self.loss.writes_data));
            io.wire.carries(carried);
        }
        let mut frame = |room: &mut [u8]| -> Result<usize, CodecError> {
            crate::tx_buf::over_slice(room, |out| {
                head.open(out);
                body.call(out)
            })
        };
        match io.lend.send_whole(
            io.wire,
            lane.priority,
            lane.reliable,
            want,
            deadline,
            &mut frame,
        ) {
            WholeFrame::Claim { room_asked } => Continue(room_asked),
            WholeFrame::Past => Continue(false),
            WholeFrame::NoRoom(LinkRoom::Gone) => Break(Err(writer_gone())),
            WholeFrame::NoRoom(_) => Break(Ok(PushOutcome::Congested)),
            WholeFrame::Refused(error) => Break(Ok(PushOutcome::Refused(error))),
            WholeFrame::Handed { offered, len } => {
                let sent = self.handed_whole(io, lane, rides, offered, len);
                Break(Ok(self.pushed(io, sent)))
            }
        }
    }

    /// A frame of `lane`, of one push's body and `len` bytes long, was written and handed over
    /// in one call of the lender, which the link made of it as `offered` says: what a claimed batch
    /// of one push settles as it leaves, answered as its send is (`Self::send_batch`).
    #[cfg(wz_whole_frames)]
    #[inline(always)]
    fn handed_whole<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        rides: Rides,
        offered: PlaceOffer,
        len: usize,
    ) -> Batched {
        // A frame handed whole is never one the link had no room to begin.
        let given_up = offered.let_go_for_room();
        #[cfg(wz_place_loss)]
        {
            self.loss.opened();
            let own = rides.messages();
            let messages = if given_up {
                self.loss.answered(own, own)
            } else {
                own
            };
            self.settle_loss(io, lane, offered, (messages, own, len));
        }
        #[cfg(not(wz_place_loss))]
        let _ = rides;
        if offered == PlaceOffer::Sent {
            Self::frame_left(io, lane);
        } else {
            self.stayed(io, offered, len);
        }
        if given_up {
            Batched::GivenUp
        } else {
            Batched::Done
        }
    }

    /// The bytes the batch may fill: the frame budget, no more than a batch the lender lends
    /// holds.
    fn batch<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &IoOf<'_, L, W, S>,
    ) -> usize {
        core::cmp::min(self.limits.frame_budget, io.lend.capacity())
    }

    /// Whether the bytes claimed hold a whole batch.
    fn spans_batch<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &IoOf<'_, L, W, S>,
    ) -> bool {
        let batch = self.batch(io);
        io.lend.written(batch).len() >= batch
    }

    /// Whether the lender still holds the bytes of the open batch; where it does not, the batch
    /// is lost with them.
    fn claim_holds<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) -> bool {
        #[cfg(any(not(wz_ring_place), test))]
        if !io.lend.holds_claim(io.wire) {
            self.lose_batch();
            self.lose(io);
            return false;
        }
        let _ = io;
        true
    }

    /// Claim the lender's bytes for a new batch that opens with a `kind` on `lane`, where the
    /// batch holds none, with its link's room asked as `room` says.
    fn claim<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        kind: BatchKind,
        room: RoomAsk<'_>,
    ) -> Reserved {
        let want = self.batch(io);
        self.claim_up_to(io, lane, kind, want, room)
    }

    /// Claim the lender's bytes for the one fragment `span` names, which leaves alone in its
    /// batch: as many as the fragment can take on the wire (`FragmentSpan::wire_bound`), no more
    /// than the batch. A lender that keeps bytes of several sizes lends the fragment bytes of its
    /// size, so the short last fragment of a chain does not hold a batch-sized slot that a
    /// fragment of the same chain then waits for.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc")
    ))]
    fn claim_fragment<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        span: &crate::frame_encode::FragmentSpan,
        room: RoomAsk<'_>,
    ) -> Reserved {
        let want = core::cmp::min(span.wire_bound(), self.batch(io));
        self.claim_up_to(io, lane, BatchKind::Fragment, want, room)
    }

    /// [`Self::claim`] of `want` bytes. Bytes the batch holds already are its, and no room is
    /// asked for them.
    fn claim_up_to<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        kind: BatchKind,
        want: usize,
        room: RoomAsk<'_>,
    ) -> Reserved {
        if self.claimed {
            return Reserved::Claimed;
        }
        let what = BatchFor {
            priority: lane.priority,
            reliable: lane.reliable,
            kind,
            #[cfg(feature = "room-promises")]
            promised: matches!(room, RoomAsk::Promised),
        };
        let (wait, within) = match room {
            RoomAsk::Within(deadline) => (Some(deadline.ask()), Some(deadline)),
            RoomAsk::AtOnce { droppable: true } => (Some(RoomWait::Drop { wait_us: 0 }), None),
            RoomAsk::AtOnce { droppable: false } => (Some(RoomWait::Block { wait_us: 0 }), None),
            _ => (None, None),
        };
        let (answer, waited_us) = io.lend.reserve(io.wire, want, what, wait);
        // In a send that ends in its call each fragment of a message that may not be dropped has the
        // whole wait (`PlaceState::chain`); one that may waits no longer than that in all.
        if let Some(deadline) = within.filter(|ask| W::KEEPS_CHAINS || ask.droppable()) {
            deadline.spend(waited_us);
        }
        self.claimed = answer == Reserved::Claimed;
        answer
    }

    /// Let the lender's bytes go where the batch they were claimed for holds nothing written: a
    /// write into the empty batch was refused.
    // Out of line: every refusal of a push or a chain lets the bytes go, and a lender's giving
    // back inlined at each of them cost more than the call.
    #[inline(never)]
    fn release<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
    ) {
        if self.claimed && self.len == 0 && !self.held() {
            io.lend.release(io.wire);
            self.claimed = false;
        }
    }

    /// [`SendPlace::push_lean`].
    #[cfg(feature = "transport-lowlatency")]
    fn push_lean<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        message: PlaceMessage,
        body: WireWriter<'_>,
        reserved: bool,
        deadline: &mut PushDeadline,
    ) -> Result<PushOutcome, SendWireError> {
        self.lost = false;
        let lane = Lane {
            priority: self.limits.conduit_of(message.priority),
            reliable: message.reliable,
        };
        #[cfg(feature = "link-loss-detail")]
        self.loss.writes(&message);
        // What the place holds leaves first: a kept batch, then an open one.
        if !self.room(io, deadline) {
            return Ok(PushOutcome::Congested);
        }
        let sent = self.send_within(io, deadline, 0, false);
        if !sent.is_done() || !self.room(io, deadline) {
            return Ok(PushOutcome::Congested);
        }
        let ask = if reserved {
            RoomAsk::not_with_bytes(true)
        } else {
            RoomAsk::Within(&mut *deadline)
        };
        if let Err(answer) = claim_answer(self.claim(io, lane, BatchKind::Frame, ask), io) {
            return answer;
        }
        match self.write_message(io, 0, None, body) {
            Ok(written) => {
                self.len = written;
                self.holds = Holds::Nothing;
                self.lane = lane;
                self.opened(message.rides);
                #[cfg(any(not(wz_ring_place), test))]
                io.lend.began();
                let sent = self.send_within(io, deadline, message.rides.messages(), false);
                Ok(self.pushed(io, sent))
            }
            // A lean message is never cut: one past bytes that end before the batch does is the
            // lender's to answer, and one past the batch is refused.
            Err(CodecError::BufferOverflow) if !self.spans_batch(io) => {
                self.release(io);
                io.lend.fell_short(io.wire)
            }
            Err(error) => {
                self.release(io);
                Ok(PushOutcome::Refused(error))
            }
        }
    }

    /// The batch is a frame opened with the body of a push that rides it as `rides` says.
    fn opened(&mut self, rides: Rides) {
        #[cfg(any(feature = "transport-batching", wz_place_loss))]
        {
            self.messages = rides.messages();
        }
        #[cfg(not(any(feature = "transport-batching", wz_place_loss)))]
        let _ = rides;
        #[cfg(wz_place_loss)]
        self.loss.opened();
    }

    /// Whether a message of `lane` riding a window where `in_window` says so joins the frame open
    /// at the end of the batch.
    fn joins(&self, lane: Lane, in_window: bool) -> bool {
        in_window && !self.held() && self.holds == Holds::Frame && self.lane == lane
    }

    /// `message` was written into the batch from `at`, zero where its frame opened with it: the batch
    /// leaves now unless the window it rides (`in_window`) holds it and the message is not express
    /// (@ `// Flush buffer or increase batch`), its link waited for as `Self::send_within` says. Where the
    /// batch stays for want of room the message is out of it again, and is its sender's to offer again
    /// or to count.
    fn written<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        message: PlaceMessage,
        in_window: bool,
        at: usize,
        deadline: &mut impl SenderDeadline,
    ) -> PushOutcome {
        #[cfg(feature = "transport-batching")]
        let blocked = at != 0 && self.blocks;
        #[cfg(feature = "transport-batching")]
        {
            self.blocks = blocked || !message.droppable;
        }
        if !message.express && in_window && io.lend.keeps_open() {
            return self.pushed(io, Batched::Done);
        }
        let own = message.rides.messages();
        // A message alone in its batch asked its link for the room of it, where that keeps none back.
        let sent = if L::OFFERS_FULL || self.holds_beside(own) {
            self.send_within(io, deadline.made(), own, false)
        } else {
            self.send_batch(io, None, own)
        };
        #[cfg(feature = "transport-batching")]
        if sent == Batched::Kept {
            self.len = at;
            self.blocks = blocked;
            self.messages = self.messages.saturating_sub(own);
            #[cfg(feature = "link-loss-detail")]
            self.loss.left_out();
        }
        #[cfg(not(feature = "transport-batching"))]
        let _ = at;
        self.pushed(io, sent)
    }

    /// What the push that wrote its message and sent what was to leave answers: whether the link
    /// failed any of it, as zenoh-pico's send answers its link's write
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`).
    /// A wire that tells no loss answers none, read off its type where the body is its own. The
    /// message's datagram the socket had no room for, given up by the place or left open without the
    /// message (`sent`), is congested on any wire: what its link let go of for want of room is not
    /// answered sent.
    #[inline(always)]
    fn pushed<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &IoOf<'_, L, W, S>,
        sent: Batched,
    ) -> PushOutcome {
        if io.tells_loss() && self.take_lost() {
            PushOutcome::Lost
        } else if sent.is_done() {
            PushOutcome::Pushed
        } else {
            PushOutcome::Congested
        }
    }

    /// Whether the batch has room for a message: nothing is kept, or the kept datagram left when
    /// offered again, at once or after one wait of the host within the message's wait, which the
    /// wait spends.
    fn room<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        deadline: &mut impl SenderDeadline,
    ) -> bool {
        // A build whose places keep nothing has nothing to offer first.
        #[cfg(not(wz_place_keeps))]
        {
            let _ = (io, deadline);
            true
        }
        #[cfg(wz_place_keeps)]
        {
            !self.held() || self.room_behind_held(io, deadline.made())
        }
    }

    /// [`Self::room`] where a datagram is kept.
    // Out of line: a push asks before and after the batch it sends, and a chain before each
    // fragment, and the offer and the wait inlined at each of them cost more than the call, which
    // a place that keeps nothing never makes.
    #[cfg(wz_place_keeps)]
    #[inline(never)]
    fn room_behind_held<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        deadline: &mut PushDeadline,
    ) -> bool {
        if !self.offer_held(io) {
            return true;
        }
        let wait_us = deadline.ask().wait_us();
        if wait_us > 0 && !io.wire.ended() {
            let waited = io.wire.wait_room(wait_us);
            if waited.room && !self.offer_held(io) {
                deadline.spend(waited.waited_us);
                return true;
            }
        }
        deadline.spend(wait_us);
        // One its senders wait for goes with the one whose wait is spent, as an open one does.
        #[cfg(feature = "transport-batching")]
        if self.awaited
            && !io.wire.waits_for_room()
            && deadline.gives_up_batch(false, self.blocks())
        {
            self.held = false;
            let _ = self.send_batch(io, Some(&mut BatchUntil::given_up()), 0);
            self.pay_stop(io);
        }
        false
    }

    /// Run `write` over the batch from `at` to its end: how many bytes it laid there, or the
    /// codec's refusal, [`CodecError::BufferOverflow`] where the message did not fit. Nothing past
    /// `at` is counted written until the caller says so.
    ///
    /// The one place a write meets the end of the batch, which is the end of the window the writer
    /// is given.
    fn write_at<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &mut IoOf<'_, L, W, S>,
        at: usize,
        write: impl FnOnce(&mut Layout<'_>) -> Result<(), CodecError>,
    ) -> Result<usize, CodecError> {
        let end = self.batch(io);
        let bytes = io.lend.bytes();
        // A lender may lend fewer bytes than its capacity for one batch: the batch ends there.
        let end = core::cmp::min(end, bytes.len());
        let room = bytes.get_mut(at..end).ok_or(CodecError::BufferOverflow)?;
        crate::tx_buf::over_slice(room, write)
    }

    /// The message `body` writes, laid into the batch from `at` ([`Self::write_at`]), behind the
    /// head of the frame it opens where it opens one.
    // Out of line: a push writes a message that joins the open frame, one that opens a frame and,
    // where its transport is lean, one with no frame, and each copy of the write cost more than
    // the call.
    #[inline(never)]
    fn write_message<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &mut IoOf<'_, L, W, S>,
        at: usize,
        head: Option<FrameHead>,
        body: WireWriter<'_>,
    ) -> Result<usize, CodecError> {
        self.write_at(io, at, |out| {
            if let Some(head) = head {
                head.open(out);
            }
            body.call(out)
        })
    }

    /// Send `body`, past the whole batch, as a chain of fragments on `lane`, each written into
    /// the batch and sent in turn, numbered in a row from the lane's next number, each number taken
    /// as its fragment leaves. A fragment after
    /// the first waits for room within the message's wait as a message does; one that finds none,
    /// or no slot, cuts the chain there with the stop fragment at its number where the build
    /// carries it (`tx-fragment-credit`), whatever the queue's policy, so its peer lets go of
    /// what it staged then and not at the next chain. A sender that may not wait and comes back
    /// for its message (`PushDeadline::keeps_chain`) has the chain kept there instead
    /// (`Self::resume_chain`). The chain is measured by its first fragment, and admitted by the
    /// link before that fragment leaves.
    ///
    /// Behind a chain that ended before its last fragment with no stop (`Self::broken`), a peer
    /// that reads no marker still holds what came of it. It appends whatever fragment carries the
    /// number it waits for, zenoh and zenoh-pico alike, and drops the first one past a number
    /// missing with what it held. So a number is left out, and the chain begins with a fragment
    /// that carries nothing (`FragmentPlan::led`): the one it drops. It is told so once: that
    /// fragment leaves the channel owing nothing, and one that finds no room leaves it owed and the
    /// number not taken, its message answered congested as any with no room is. Every peer is told
    /// so, whatever level it announced: a listening zenoh-pico answers the level it was offered and
    /// reads no marker
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `iam._body._init._patch = tmsg._body._init._patch;`), and one that reads them drops the
    /// first fragment past a gap too, and starts at the marker of the one behind it.
    ///
    /// Where the place keeps a chain (`KeptChain`), it is its sender's, back for it
    /// (`Self::resume_chain`): gone on with from the fragment that found no room.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc")
    ))]
    // Out of line: what a chain keeps between its fragments would lie under every message that
    // fits one frame, below the body that lays it out.
    #[inline(never)]
    fn chain<const KEEPS: bool, L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        deadline: &mut PushDeadline,
        body: WireWriter<'_>,
    ) -> Result<PushOutcome, SendWireError> {
        use crate::frame_encode::FragmentBody;

        let covered = KEEPS && deadline.is_covered();
        let probing = KEEPS && deadline.is_probe();
        let message = FragmentBody::Encoded(body);
        #[cfg(feature = "tx-kept-chain")]
        let kept = if KEEPS { self.kept.take() } else { None };
        // Nothing of it is numbered or written, so its sender comes back with the message whole. A
        // chain begun before the hold goes on: its peer reads nothing else on the lane until then.
        #[cfg(wz_chain_hold)]
        if KEEPS && kept.is_none() && deadline.holds_chain() {
            self.release(io);
            return Ok(PushOutcome::Congested);
        }
        #[cfg(feature = "tx-kept-chain")]
        let mut plan = kept.map_or_else(|| self.planned(io, lane), |kept| kept.plan);
        #[cfg(not(feature = "tx-kept-chain"))]
        let mut plan = self.planned(io, lane);
        while let Some(span) = plan.next_span() {
            // A fragment after the first waits for room within the message's wait as a message
            // does: behind a kept datagram, and on its link unless the sender holds that room (a
            // covered wait). One that finds none, or no bytes to be written into, cuts the chain
            // there; a link whose writer went takes no more of it. The first is written in the
            // bytes claimed for the frame the message did not fit, which are asked for no more.
            #[cfg(any(not(wz_ring_place), test))]
            if self.claimed && !self.held() {
                io.lend.reopened(BatchFor {
                    priority: lane.priority,
                    reliable: lane.reliable,
                    kind: BatchKind::Fragment,
                    #[cfg(feature = "room-promises")]
                    promised: covered,
                });
            }
            // Asked with the fragment's bytes, unless the sender holds the room (a covered
            // wait).
            let room = if !self.room(io, deadline) {
                Reserved::NoRoom(LinkRoom::Congested)
            } else {
                let ask = if covered {
                    RoomAsk::not_with_bytes(true)
                } else {
                    RoomAsk::Within(&mut *deadline)
                };
                self.claim_fragment(io, lane, &span, ask)
            };
            match room {
                Reserved::Claimed => {}
                Reserved::Unlent => {
                    self.cut_chain(io, lane, !probing && !span.first);
                    return io.lend.unlent(io.wire);
                }
                Reserved::NoRoom(LinkRoom::Gone) => return Err(writer_gone()),
                // A sender that comes back for its message has the chain kept here, its
                // number untaken, and nothing else written on the place until it does: the
                // wait between two fragments is made with nothing held, as the place may not
                // be held across a wait, and is still within the message's one deadline,
                // upstream's queue waiting for each fragment's batch until it
                // (`io/zenoh-transport/src/common/pipeline.rs` @
                // `// Wait for an available batch until deadline`).
                #[cfg(feature = "tx-kept-chain")]
                Reserved::NoRoom(_) if KEEPS && deadline.keeps_chain() => {
                    plan.back_to(&span);
                    return Ok(self.keep_chain(lane, plan, deadline));
                }
                // A probe waited for nothing, so its cut is not the message's expiry: the
                // message is its caller's, whose own wait for room bounds it, as is one of
                // which nothing left but the fragment that led its chain.
                Reserved::NoRoom(_) => {
                    self.cut_chain(io, lane, !probing && !span.first);
                    return Ok(if span.first || deadline.droppable() || probing {
                        PushOutcome::Congested
                    } else {
                        PushOutcome::ChainExpired
                    });
                }
            }
            // A transport whose fragments are paid for out of a finite budget pays for this
            // one; one that cannot cuts the chain, outside the budget, as one with no room,
            // its stop written in the bytes the fragment was claimed.
            #[cfg(feature = "tx-fragment-credit")]
            if !span.first && deadline.credits_fragments() && !io.wire.take_fragment() {
                self.cut_chain(io, lane, !probing);
                self.release(io);
                return Err(SendWireError::FragmentTxBudgetExhausted);
            }
            let (len, written) = match self.write_span(io, &span, message, lane) {
                Ok(written) => written,
                Err(error) => {
                    self.release(io);
                    return Ok(PushOutcome::Refused(error));
                }
            };
            // The plan, not the span, says whether this write measured the message: only the first
            // fragment is written while the plan waits on one. Asked of the span, the test the
            // steps before the write already made would have the write compiled once for each.
            if plan.awaits_measure() {
                plan.measure(len);
                // Only a sender that does not wait, or a budget of fragments, refuses a chain.
                if KEEPS || cfg!(feature = "tx-fragment-credit") {
                    let before_last = plan.remaining_fragments().saturating_mul(self.batch(io));
                    if let Some(answer) = io.wire.admit_chain(lane.priority, before_last, deadline)
                    {
                        self.release(io);
                        return answer;
                    }
                }
            }
            #[cfg(any(not(wz_ring_place), test))]
            io.lend.began();
            self.len = written;
            // What leads a chain carries nothing, and tells the peer the end of the one before it. A
            // chain none of which left owes its peer nothing, and one that did not leave whole is
            // told by the next one there.
            self.holds = if span.more && span.end != 0 {
                Holds::Part
            } else {
                Holds::End
            };
            self.lane = lane;
            self.sn = span.sn;
            #[cfg(wz_place_loss)]
            self.loss.fragment(span.first, span.more);
            let wait_us = deadline.ask().wait_us();
            // Nothing of a chain goes out behind a fragment of it its link lost, or its socket had
            // no room for and the place gave up: the receiver lets go of what it staged at the
            // first number missing, and zenoh-pico's chain ends there
            // (`vendor/zenoh-pico/src/transport/common/tx.c` @
            // `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`). One given up
            // ends it as a chain cut for want of room does, its message its sender's drop, but
            // with no stop, which the socket that refused it would refuse: the next chain tells
            // the peer. A chain none of which left is the caller's, as one that found no room for
            // its first is.
            let mut until = BatchUntil {
                wait_us,
                gives_up: true,
                #[cfg(wz_place_keeps)]
                comes_back: false,
            };
            let given_up = !self.send_batch(io, Some(&mut until), 1).is_done();
            // Kept from there for a sender that comes back, as one with no room before it is written.
            #[cfg(feature = "tx-kept-chain")]
            if given_up && KEEPS && !span.first && deadline.keeps_chain() {
                plan.back_to(&span);
                return Ok(self.keep_chain(lane, plan, deadline));
            }
            if given_up {
                #[cfg(feature = "link-loss-detail")]
                if !span.first && !probing {
                    self.tell_cut(io, lane);
                }
                return Ok(if span.first || deadline.droppable() || probing {
                    PushOutcome::Congested
                } else {
                    PushOutcome::ChainExpired
                });
            }
            // One the link failed left nothing either: its number stays the lane's next, so the
            // next chain leaves out that one and no other.
            if self.lost {
                #[cfg(wz_place_loss)]
                if span.more {
                    self.loss.fragment(false, false);
                    self.settle_loss(io, lane, PlaceOffer::Failed, (0, 0, 0));
                }
                break;
            }
            // Where a send ends in its call each fragment of a message that may not be dropped has
            // the message's whole wait, as each write of zenoh-pico's chain has its socket's whole
            // timeout: no ask spent any of it (`PlaceState::claim_up_to`) but the wait behind a kept
            // datagram. A fragment adds nothing to what one that may be dropped waits in all.
            if KEEPS || cfg!(wz_place_keeps) {
                deadline.next_fragment();
            }
        }
        Ok(self.pushed(io, Batched::Done))
    }

    /// Keep the rest of a chain on `lane`, `plan` at the fragment that found no room, for the
    /// sender `deadline` names: what its push answers.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    fn keep_chain(
        &mut self,
        lane: Lane,
        plan: crate::frame_encode::FragmentPlan,
        deadline: &PushDeadline,
    ) -> PushOutcome {
        self.kept = Some(KeptChain {
            sender: deadline.sender(),
            lane,
            plan,
            #[cfg(wz_chain_to_end)]
            to_end: deadline.goes_to_end(),
        });
        PushOutcome::Congested
    }

    /// The plan of a chain begun on `lane` now, led where the channel's last one was cut
    /// (`Self::broken`). It takes no number: the chain's fragments take theirs as they leave.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc")
    ))]
    #[inline(always)]
    fn planned<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &IoOf<'_, L, W, S>,
        lane: Lane,
    ) -> crate::frame_encode::FragmentPlan {
        crate::frame_encode::FragmentPlan::measured_by_first(
            self.batch(io),
            io.sns.next(lane.priority, lane.reliable),
            io.sns.ring(),
            ext_qos(lane.priority),
        )
        .led(self.broken & io.sns.channel(lane.priority, lane.reliable) != 0)
    }

    /// The chain kept on the place for its sender (`KeptChain`), gone on with where that sender
    /// came back for it on its lane (`PushDeadline::of_sender`) with the message it was cut from
    /// (`KeptChain`): from the fragment that found no room, at the lane's next number, which
    /// nothing took meanwhile. Its sender back with another message cuts it, and that message is
    /// sent as any, in the room the link had, the peer told of the chain's end behind it
    /// (`Self::broken`); an answer's, which comes back with the message it was refused alone, lost it (`tx_deadline::answer_sender`). A chain no one comes back for goes
    /// on with its message too, where a sender of many messages brings it, and gives way to every
    /// other message, whoever sends it on whichever channel, as one does whose sender may not come back
    /// (`tx_deadline::waits_for_no_maker`). Another sender is answered
    /// congested, as a sender behind a chain is answered by the link that holds its fragments, and
    /// is the caller's to send again. Two other senders cut the kept chain so too and are sent: a blocking one whose wait was spent (`PushDeadline::waited_out`), which
    /// waited longer than the keeper may; and one that holds the room it sends in (`ride`'s
    /// `reserved`), whose room was promised and is not to be refused, where upstream's sender
    /// would wait for the stage lock the chain's pusher holds: no such wait is made under the
    /// place, so the chain gives way, and its sender, finding nothing kept, sends its message
    /// whole again, which loses nothing upstream's wait would not. None cuts a chain that goes
    /// to its end (`PushDeadline::to_the_end`): its other links were sent the message on the
    /// promise that this one takes it whole, and no room is promised behind it
    /// (`Self::room_is_owed`). A message that would cut the chain and holds no promise of room
    /// cuts it only where its link has the room of its frame within `deadline`, which the ask
    /// spends; one it has none for is answered as the link answers and leaves the chain kept, so
    /// a sender that comes back with the cut message after it goes on from where it was cut.
    /// `None` where no chain is kept, or once the message has cut it.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    // Out of line: few messages find a chain kept.
    #[inline(never)]
    fn resume_chain<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        ride: PlaceRide,
        deadline: &mut PushDeadline,
        body: WireWriter<'_>,
    ) -> Option<Result<PushOutcome, SendWireError>> {
        let kept = self.kept?;
        let sender = deadline.sender();
        let on_lane = kept.lane == lane;
        // A sender that names none is not the one that gave the chain up.
        let given_up =
            kept.sender == NO_SENDER || crate::tx_deadline::waits_for_no_maker(kept.sender);
        let its_sender = !given_up && same_sender(kept.sender, sender) && on_lane;
        let comes_back = if given_up {
            sender & MANY_MESSAGES != 0
        } else {
            kept.sender == sender
        };
        if on_lane
            && comes_back
            && kept.plan.cuts(crate::tx_buf::encoded_len(body))
            && (sender & MANY_MESSAGES == 0 || self.digest == message_digest(body))
        {
            return Some(self.chain::<true, _, _, _>(io, lane, deadline, body));
        }
        #[cfg(wz_chain_to_end)]
        if !its_sender && kept.to_end {
            return Some(Ok(PushOutcome::Congested));
        }
        let gives_way = given_up || deadline.waited_out();
        if !its_sender && !gives_way && !ride.reserved {
            return Some(Ok(PushOutcome::Congested));
        }
        // A cut made for a message the link then refuses would leave the chain's fragments on the
        // wire for nothing, and its sender back with the cut message would begin it again behind
        // them: a peer that marks no chain's start joins the two.
        if !ride.reserved {
            if !self.room(io, deadline) {
                return Some(Ok(PushOutcome::Congested));
            }
            let kind = if ride.in_window {
                BatchKind::Batch
            } else {
                BatchKind::Frame
            };
            let claimed = self.claim(io, lane, kind, RoomAsk::Within(deadline));
            if let Err(answer) = claim_answer(claimed, io) {
                return Some(answer);
            }
            self.release(io);
        }
        // Cut with no stop of its own (`Self::broken`): sent here it would take the room the
        // message was just shown.
        self.kept = None;
        None
    }

    /// The fragment `span` names of `message`, written into the empty batch on `lane`: the
    /// message's length as this write measured it, and how many bytes were written.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc")
    ))]
    // Out of line: inlined in the chain's loop, the first fragment and the ones after it were
    // compiled a write each.
    #[inline(never)]
    fn write_span<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &mut IoOf<'_, L, W, S>,
        span: &crate::frame_encode::FragmentSpan,
        message: crate::frame_encode::FragmentBody<'_>,
        lane: Lane,
    ) -> Result<(usize, usize), CodecError> {
        let mut len = 0;
        let written = self.write_at(io, 0, |out| {
            len = crate::frame_encode::write_fragment(
                out,
                span,
                message,
                lane.reliable,
                ext_qos(lane.priority),
            )?;
            Ok(())
        })?;
        Ok((len, written))
    }

    /// Cut the chain on `lane` whose next fragment found no room or no slot, or no budget where
    /// the queue credits its fragments. Its message is `lost`, unless its sender sends it again.
    /// That fragment's number is the lane's next, since nothing of it left.
    ///
    /// The peer is told as the next chain begins (`Self::chain`), and at once where the build
    /// carries the stop fragment ([`Self::tell_end`]), behind a kept datagram once that left; a frame
    /// between the two follows with no gap. The zenoh-pico preset sends no stop: its chain ends where it was cut
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_Z_RETURN_IF_ERR(_z_link_send_wbuf(`;
    /// `chain_cut_without_a_stop_fragment::a_chain_cut_for_room_ends_where_it_was_cut`).
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    // Out of line where it sends the stop: a chain is cut from each place that finds it no room,
    // none of them a path a frame that leaves takes. Elsewhere it tells the loss alone.
    #[cfg_attr(feature = "tx-fragment-credit", inline(never))]
    #[cfg_attr(not(feature = "tx-fragment-credit"), inline(always))]
    fn cut_chain<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        lost: bool,
    ) {
        #[cfg(feature = "link-loss-detail")]
        if lost {
            self.tell_cut(io, lane);
        }
        #[cfg(feature = "tx-fragment-credit")]
        if self.held() {
            #[cfg(wz_place_keeps)]
            {
                self.stop = Some(lane);
            }
        } else {
            self.tell_end(io, lane, false);
        }
        #[cfg(not(feature = "tx-fragment-credit"))]
        let _ = (io, lane, lost);
        #[cfg(not(feature = "link-loss-detail"))]
        let _ = lost;
    }

    /// The chain being sent on `lane` was cut with some of it gone: its message, where it is data,
    /// is data a frame had taken and the place lost, though its sender counts its drop.
    #[cfg(all(
        feature = "link-loss-detail",
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    fn tell_cut<L, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &self,
        io: &IoOf<'_, L, W, S>,
        lane: Lane,
    ) {
        if self.loss.data != 0 {
            let cut = LostMessages {
                all: 0,
                own: 0,
                bytes: 0,
                framed_data: 1,
            };
            io.wire.lost_messages(cut, lane.priority, lane.reliable);
        }
    }

    /// Tell the peer the end of the chain on `lane` that left in part, where one did: a fragment that
    /// carries nothing, one number past the lane's next, which leaves on nothing. A peer that reads
    /// no marker lets go of what it staged at the number missing, and one that reads them at the
    /// marker: the First that would lead the next chain where `first` says so, and else the stop
    /// (`0x3 Drop`) of a chain being cut.
    ///
    /// Sent outside the room a message waits for, as zenoh's queue sends it in a batch outside its
    /// pool for every chain cut once its first fragment left
    /// (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `// Otherwise, an ephemeral batch is created to send the stop fragment`), and without waiting:
    /// kept where the socket refuses it and the place keeps, as a fragment is. One that does not
    /// leave, for want of a slot or of room or as its link fails it, leaves the end owed and its
    /// number the lane's (`Self::left`), so the channel's next frame follows the fragment that left
    /// with no gap, and the next chain tells the peer.
    #[cfg(all(
        any(feature = "tx-fragment-credit", wz_tells_cut),
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    fn tell_end<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        first: bool,
    ) {
        let Lane { priority, reliable } = lane;
        if self.broken & io.sns.channel(priority, reliable) == 0 {
            return;
        }
        let sn = crate::sn::increment(io.sns.ring(), io.sns.next(priority, reliable));
        // Bytes for a head: it carries none of a message.
        let span = crate::frame_encode::FragmentSpan {
            sn,
            start: 0,
            end: 0,
            more: true,
            first,
        };
        // One no bytes are lent for is no message refused, and is counted as none
        // (`BatchLend::unlent`).
        if self.claim_fragment(io, lane, &span, RoomAsk::Asked) != Reserved::Claimed {
            return;
        }
        let written = self.write_at(io, 0, |out| {
            crate::frame_encode::write_empty_fragment(out, sn, reliable, first, ext_qos(priority));
            Ok(())
        });
        let Ok(written) = written else {
            self.release(io);
            return;
        };
        self.len = written;
        self.holds = Holds::End;
        self.lane = lane;
        self.sn = sn;
        #[cfg(any(not(wz_ring_place), test))]
        io.lend.began();
        let _ = self.send_batch(io, None, 0);
    }

    /// A build that cuts no chain, or has no buffer to cut one from, refuses a message past the
    /// batch, as its codec refuses one past a buffer.
    #[cfg(not(all(
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc")
    )))]
    fn chain<const KEEPS: bool, L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
        &mut self,
        io: &mut IoOf<'_, L, W, S>,
        lane: Lane,
        deadline: &mut PushDeadline,
        body: WireWriter<'_>,
    ) -> Result<PushOutcome, SendWireError> {
        let _ = (lane, deadline, body);
        self.release(io);
        io.wire.past_batch()
    }
}

/// The push's answer where the claim of a frame's bytes, made with its link's room, holds none:
/// congested where the link has no room, refused as its writer's where that went, and the
/// lender's answer where it lent no bytes.
#[cfg(wz_data_send)]
fn claim_answer<L: BatchLend<W>, W: PlaceWire + ?Sized, S: Counts + ?Sized>(
    claimed: Reserved,
    io: &IoOf<'_, L, W, S>,
) -> Result<(), Result<PushOutcome, SendWireError>> {
    match claimed {
        Reserved::Claimed => Ok(()),
        Reserved::Unlent => Err(io.lend.unlent(io.wire)),
        Reserved::NoRoom(LinkRoom::Gone) => Err(Err(writer_gone())),
        Reserved::NoRoom(_) => Err(Ok(PushOutcome::Congested)),
    }
}

/// The answer of a push whose link's writer went: refused before anything of it is written or
/// numbered.
#[cfg(wz_data_send)]
fn writer_gone() -> SendWireError {
    SendWireError::TransportUnavailable
}

/// The QoS extension a frame of `priority` carries: none at the default priority, as a unicast
/// frame carries none, and none in a build without per-priority conduits.
#[cfg(wz_data_send)]
fn ext_qos(priority: Priority) -> Option<Priority> {
    #[cfg(feature = "transport-qos")]
    {
        (priority != Priority::DEFAULT).then_some(priority)
    }
    #[cfg(not(feature = "transport-qos"))]
    {
        let _ = priority;
        None
    }
}

/// The conduit a message of `priority` rides in a group that carries priorities where
/// `per_priority` says so: its own there, the group's one conduit otherwise, as zenoh-pico's
/// multicast transport has one.
pub fn conduit_of(per_priority: bool, priority: Priority) -> Priority {
    #[cfg(feature = "transport-qos")]
    if per_priority {
        return priority;
    }
    #[cfg(not(feature = "transport-qos"))]
    let _ = (per_priority, priority);
    Priority::DEFAULT
}

/// A send place as its holder keeps it, written through a shared reference by one sender
/// at a time: a word of the runtime's kind (`W`, an atomic where the senders are threads) marks
/// the sender inside, and a second that comes while it is held, another thread or the same task
/// from inside the first's wait, is answered so and does not reach the place.
pub struct SendCell<W, B, const C: usize = GROUP_SN_CONDUITS> {
    busy: W,
    place: UnsafeCell<SendPlace<B, C>>,
}

impl<W: WordCell, B, const C: usize> SendCell<W, B, C> {
    /// `place`, with no sender inside.
    pub fn new(place: SendPlace<B, C>) -> Self {
        Self {
            busy: W::new(0),
            place: UnsafeCell::new(place),
        }
    }

    /// Run `f` on the place where no other sender is inside it now: `None`, and `f` not run,
    /// where one is.
    pub fn try_with<U>(&self, f: impl FnOnce(&mut SendPlace<B, C>) -> U) -> Option<U> {
        self.busy
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        let _leave = Leave(&self.busy);
        // SAFETY: the word went from 0 to 1 in this call, and only this call's leave sets it to 0
        // again, after `f` returned or unwound: no other reference to the place is made until
        // then.
        Some(f(unsafe { &mut *self.place.get() }))
    }

    /// Whether a sender is inside the place now.
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed) != 0
    }
}

/// The sender inside a [`SendCell`] leaves as this goes, however its call ends.
struct Leave<'a, W: WordCell>(&'a W);

impl<W: WordCell> Drop for Leave<'_, W> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Release);
    }
}

// SAFETY: the place is reached only through `try_with`, which lets one caller in at a time by the
// word's compare-and-exchange, an atomic one where the word is shared between threads (`W: Sync`),
// and whose acquire and release order each holder's writes before the next holder's reads. The
// place itself moves between threads that way, so it is `Send`.
unsafe impl<W: WordCell + Sync, B: Send, const C: usize> Sync for SendCell<W, B, C> {}

#[cfg(all(test, feature = "alloc", wz_data_send))]
mod tests {
    use alloc::collections::VecDeque;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};

    use sce_forge_runtime::codec::CodecError;

    use super::{
        BatchBytes, BatchFor, BatchKind, BatchLend, BatchWait, OwnBatch, PlaceMessage, PlaceOffer,
        PlaceRide, PlaceWire, Rides, RingBatch, SendCell, SendPlace, Waited,
    };
    use crate::limits::SessionLimits;
    use crate::link::{LinkRoom, RoomAnswer, RoomWait};
    use crate::policy::SessionPolicy;
    use crate::qos::Priority;
    use crate::send_wire_error::SendWireError;
    use crate::session_init_params::TxQueueConf;
    use crate::sn::{mask_from_res, ConduitSn, MulticastTxConduits};
    use crate::transport_tx::GroupTxLimits;
    use crate::tx_buf::{Layout, WireWriter};
    use crate::tx_deadline::LateDeadline;
    use crate::tx_deadline::PushDeadline;
    use crate::tx_deadline::PushOutcome;
    use crate::tx_ring::TxRing;
    #[cfg(feature = "transport-fragmentation")]
    use crate::wire_const::T_MID_FRAGMENT;
    use crate::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};

    /// A datagram the link had no room to begin is given up in every build; one its link let go for
    /// want of room only where a route of the build can give it up, a group's or, over a host's
    /// sockets, a unicast session's. Turned red by a give-up of a datagram let go that another build
    /// compiles, or by one such a build loses.
    #[test]
    fn only_a_build_with_a_route_that_does_gives_up_a_datagram_let_go_for_room() {
        let lets_go = cfg!(wz_room_let_go);
        assert!(PlaceOffer::Full.given_up() && !PlaceOffer::Full.let_go_for_room());
        assert_eq!(PlaceOffer::NoRoom.given_up(), lets_go);
        assert_eq!(PlaceOffer::NoRoom.let_go_for_room(), lets_go);
        for offered in [PlaceOffer::Sent, PlaceOffer::Failed, PlaceOffer::Closed] {
            assert!(
                !offered.given_up() && !offered.let_go_for_room(),
                "{offered:?}"
            );
        }
    }

    /// The group's socket: what it took, in order, how many more it takes before it is full, and
    /// what the host's waits did. Each wait frees `frees` datagrams of room.
    #[derive(Default)]
    struct Socket {
        seen: RefCell<Vec<Vec<u8>>>,
        room: Cell<usize>,
        frees: Cell<usize>,
        /// Whether a wait answers room its next offer does not find.
        tells_room: Cell<bool>,
        waits: Cell<usize>,
        fail: Cell<bool>,
        /// Whether it lets each datagram go for want of room, as a host's socket does.
        lets_go: Cell<bool>,
        /// Whether whoever holds a batch it refused waits for its room with the place let go of.
        waits_apart: Cell<bool>,
        /// What it answers of a batch let go so whose messages were answered as sent.
        loses_let_go: Cell<bool>,
        /// How many batches let go so it was told of ahead of a push.
        #[cfg(feature = "transport-batching")]
        ahead: Cell<usize>,
        closed: Cell<bool>,
        ended: Cell<bool>,
        given_up: Cell<usize>,
        /// The lane of each datagram offered, in turn.
        lanes: RefCell<Vec<(Priority, bool)>>,
        /// What the link answers each ask for a frame's room, in turn; room once they run out.
        rooms: RefCell<VecDeque<LinkRoom>>,
        room_asks: Cell<usize>,
        /// The wait of each ask for a frame's room, in turn.
        asked: RefCell<Vec<RoomWait>>,
        /// The offers, by their place in `lanes`, that the stack fails.
        fail_offers: RefCell<Vec<usize>>,
        /// The messages the place said were lost, summed.
        #[cfg(feature = "link-loss-count")]
        lost: Cell<u32>,
        /// What it answers a chain before its first fragment, where it refuses each.
        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        refuses_chain: Cell<Option<Result<PushOutcome, SendWireError>>>,
        /// Which of the fragments it is asked to pay for next it does not, counted from one; it
        /// pays for every one where this is zero.
        #[cfg(all(
            feature = "tx-fragment-credit",
            feature = "transport-fragmentation",
            wz_data_send
        ))]
        unpaid: Cell<usize>,
        /// Those of them that were data the place had taken into a frame, and the chains it cut.
        #[cfg(feature = "link-loss-detail")]
        framed_data_lost: Cell<u32>,
    }

    impl Socket {
        fn with_room(room: usize) -> Self {
            let socket = Self::default();
            socket.room.set(room);
            socket
        }

        fn seen(&self) -> Vec<Vec<u8>> {
            self.seen.borrow().clone()
        }
    }

    impl PlaceWire for Socket {
        fn loses_let_go(&self) -> bool {
            self.loses_let_go.get()
        }

        fn waits_for_room(&self) -> bool {
            !self.waits_apart.get()
        }

        #[cfg(any(feature = "transport-batching", wz_place_keeps))]
        fn offer_kept(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
            if self.lets_go.get() && self.waits_apart.get() {
                return PlaceOffer::Full;
            }
            self.offer(datagram, priority, reliable)
        }

        #[cfg(feature = "transport-batching")]
        fn lost_ahead(&self) {
            self.ahead.set(self.ahead.get() + 1);
        }

        fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
            self.lanes.borrow_mut().push((priority, reliable));
            if self.closed.get() {
                return PlaceOffer::Closed;
            }
            let at = self.lanes.borrow().len() - 1;
            if self.fail.get() || self.fail_offers.borrow().contains(&at) {
                return PlaceOffer::Failed;
            }
            if self.lets_go.get() {
                return PlaceOffer::NoRoom;
            }
            if self.room.get() == 0 {
                return PlaceOffer::Full;
            }
            self.room.set(self.room.get() - 1);
            self.seen.borrow_mut().push(datagram.to_vec());
            PlaceOffer::Sent
        }

        fn wait_room(&self, wait_us: u64) -> Waited {
            self.waits.set(self.waits.get() + 1);
            self.room.set(self.room.get() + self.frees.get());
            Waited {
                room: self.frees.get() > 0 || self.tells_room.get(),
                waited_us: wait_us.min(1),
            }
        }

        fn ended(&self) -> bool {
            self.ended.get()
        }

        fn gave_up(&self, _bytes: usize) {
            self.given_up.set(self.given_up.get() + 1);
        }

        #[cfg(all(feature = "transport-fragmentation", wz_data_send))]
        fn admit_chain(
            &self,
            _priority: Priority,
            _before_last: usize,
            _deadline: &PushDeadline,
        ) -> Option<Result<PushOutcome, SendWireError>> {
            self.refuses_chain.get()
        }

        #[cfg(all(
            feature = "tx-fragment-credit",
            feature = "transport-fragmentation",
            wz_data_send
        ))]
        fn take_fragment(&self) -> bool {
            let unpaid = self.unpaid.get();
            self.unpaid.set(unpaid.saturating_sub(1));
            unpaid != 1
        }

        #[cfg(feature = "link-loss-count")]
        fn lost_messages(
            &self,
            messages: super::LostMessages,
            _priority: Priority,
            _reliable: bool,
        ) {
            self.lost.set(self.lost.get() + messages.all);
            #[cfg(feature = "link-loss-detail")]
            self.framed_data_lost
                .set(self.framed_data_lost.get() + messages.framed_data);
        }

        fn frame_room(&self, _priority: Priority, _reliable: bool, wait: RoomWait) -> RoomAnswer {
            self.room_asks.set(self.room_asks.get() + 1);
            self.asked.borrow_mut().push(wait);
            RoomAnswer::at_once(
                self.rooms
                    .borrow_mut()
                    .pop_front()
                    .unwrap_or(LinkRoom::Free),
            )
        }
    }

    /// A group whose batch is `batch` bytes, numbered on the 28-bit ring.
    fn limits(batch: usize) -> GroupTxLimits {
        GroupTxLimits {
            frame_budget: batch,
            sn_mask: mask_from_res(0x02),
            qos: false,
            compresses: false,
        }
    }

    /// The waits of a sender whose droppable messages wait `drop_wait_us` for room and whose
    /// blocking ones wait a second.
    fn waits(drop_wait_us: u64) -> TxQueueConf {
        TxQueueConf {
            wait_before_drop_us: drop_wait_us,
            wait_before_close_us: 1_000_000,
            ..TxQueueConf::of_snapshot(&SessionPolicy::defaults(), &SessionLimits::BUILD)
        }
    }

    /// The place a test writes: its batch in a buffer of its own.
    type Place = SendPlace<OwnBatch<Vec<u8>>>;

    fn place(batch: usize, holds: bool) -> Place {
        SendPlace::new(OwnBatch::new(vec![0; 256]), limits(batch), holds)
    }

    fn message(reliable: bool, droppable: bool) -> PlaceMessage {
        PlaceMessage {
            priority: Priority::DEFAULT,
            reliable,
            express: false,
            droppable,
            #[cfg(feature = "link-loss-detail")]
            control: false,
            rides: Rides::Alone,
        }
    }

    /// A body that writes `bytes`.
    fn body(bytes: &'static [u8]) -> impl Fn(&mut Layout<'_>) -> Result<(), CodecError> {
        crate::tx_buf::kept_body(bytes)
    }

    fn push<const C: usize>(
        place: &mut SendPlace<impl BatchLend<Socket>, C>,
        socket: &Socket,
        message: PlaceMessage,
        bytes: &'static [u8],
    ) -> PushOutcome {
        push_within(place, socket, message, bytes, &waits(0))
    }

    /// `bytes` pushed within the wait its message's class has in `tx_queue`.
    fn push_within<const C: usize>(
        place: &mut SendPlace<impl BatchLend<Socket>, C>,
        socket: &Socket,
        message: PlaceMessage,
        bytes: &'static [u8],
        tx_queue: &TxQueueConf,
    ) -> PushOutcome {
        let body = body(bytes);
        place
            .push(socket, message, WireWriter::new(&body), tx_queue)
            .expect("no chain is refused")
    }

    /// `bytes` pushed riding as `ride` says, within the wait its message's class has.
    fn ride(
        place: &mut Place,
        socket: &Socket,
        message: PlaceMessage,
        bytes: &'static [u8],
        ride: PlaceRide,
    ) -> Result<PushOutcome, SendWireError> {
        ride_within(place, socket, message, bytes, ride, &waits(0))
    }

    /// [`ride`] within the wait its message's class has in `tx_queue`.
    fn ride_within(
        place: &mut Place,
        socket: &Socket,
        message: PlaceMessage,
        bytes: &'static [u8],
        ride: PlaceRide,
        tx_queue: &TxQueueConf,
    ) -> Result<PushOutcome, SendWireError> {
        let body = body(bytes);
        let deadline = PushDeadline::new(message.droppable, tx_queue);
        place.push_riding(socket, message, WireWriter::new(&body), ride, &mut {
            deadline
        })
    }

    /// A ride outside any window, the link's room asked.
    const ALONE: PlaceRide = PlaceRide {
        in_window: false,
        reserved: false,
    };

    /// A frame of `reliable`'s channel at `sn` (one byte of VLE), carrying `bodies`.
    fn frame(reliable: bool, sn: u8, bodies: &[&[u8]]) -> Vec<u8> {
        let header = if reliable {
            T_MID_FRAME | FLAG_T_FRAME_R
        } else {
            T_MID_FRAME
        };
        let mut frame = vec![header, sn];
        for body in bodies {
            frame.extend_from_slice(body);
        }
        frame
    }

    /// The next reliable and best-effort numbers the place advertises on its default conduit.
    fn advertised(place: &SendPlace<impl BatchBytes>) -> (u64, u64) {
        let mut on = MulticastTxConduits::new(mask_from_res(0x02));
        place.advertise(&mut on);
        let default = on.advertise_default();
        (
            crate::sn::to_wire(default.next_reliable),
            crate::sn::to_wire(default.next_best_effort),
        )
    }

    /// A message leaves at once as a frame of its own, written behind a header numbered with the
    /// next number of its channel, each channel numbered apart, and the JOIN states the numbers
    /// past them. Turned red by a frame numbered on the wrong channel, a number taken twice, or a
    /// frame that does not leave in the call.
    #[test]
    fn a_message_leaves_as_a_frame_numbered_on_its_channel() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Pushed
        );
        assert_eq!(
            push(&mut place, &socket, message(false, true), b"c"),
            PushOutcome::Pushed
        );
        assert_eq!(
            socket.seen(),
            [
                frame(true, 0, &[b"a"]),
                frame(true, 1, &[b"b"]),
                frame(false, 0, &[b"c"])
            ]
        );
        assert_eq!(advertised(&place), (2, 1));
    }

    /// Each datagram reaches the wire with the lane of the frame it carries, and a transport
    /// message with the control conduit's reliable channel. Turned red by a batch offered on
    /// another lane than its frame's, which a link whose queues are per lane sends wrong.
    #[test]
    fn a_batch_is_offered_on_the_lane_of_its_frame() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        assert_eq!(
            push(&mut place, &socket, message(false, true), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Pushed
        );
        assert!(place.send_unframed(&socket, b"x", &mut BatchWait::up_to(1_000)));
        assert_eq!(
            *socket.lanes.borrow(),
            [
                (Priority::DEFAULT, false),
                (Priority::DEFAULT, true),
                (Priority::Control, true)
            ]
        );
    }

    /// A place that sends on one conduit numbers its frames from that conduit's two channels, from
    /// the origin it starts at; the CONTROL is the group's place, started at the same origin,
    /// whose frames take the same numbers. Turned red by a place whose numbers are not its own
    /// (`numbered` dropping them) or a start that misses a channel.
    #[test]
    fn a_place_over_one_conduits_numbers_takes_its_frames_numbers_there() {
        let mut places = (
            SendPlace::numbered(
                OwnBatch::new(vec![0; 256]),
                ConduitSn::new(0, mask_from_res(0x02)),
                limits(64),
                false,
            ),
            place(64, false),
        );
        places.0.start_at(5);
        places.1.start_at(5);
        let one = Socket::with_room(8);
        let every = Socket::with_room(8);
        for (reliable, bytes) in [(true, b"a"), (false, b"b"), (true, b"c")] {
            assert_eq!(
                push(&mut places.0, &one, message(reliable, false), bytes),
                PushOutcome::Pushed
            );
            assert_eq!(
                push(&mut places.1, &every, message(reliable, false), bytes),
                PushOutcome::Pushed,
                "CONTROL"
            );
        }
        let sent = [
            frame(true, 5, &[b"a"]),
            frame(false, 5, &[b"b"]),
            frame(true, 6, &[b"c"]),
        ];
        assert_eq!(one.seen(), sent);
        assert_eq!(every.seen(), sent, "CONTROL");
        assert_eq!(places.0.next_sn(Priority::DEFAULT, true), 7);
        assert_eq!(places.0.next_sn(Priority::DEFAULT, false), 6);
    }

    /// The conduits start where the group's link states, and the first frame takes that number.
    /// Turned red by a start that leaves a channel at 0.
    #[test]
    fn the_first_frame_takes_the_number_the_place_starts_at() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        place.start_at(9);
        assert_eq!(
            push(&mut place, &socket, message(false, true), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen(), [frame(false, 9, &[b"a"])]);
        assert_eq!(advertised(&place), (9, 10));
    }

    /// What is laid ahead leaves in one datagram with the next message of its lane, which takes the
    /// number it would have; where that is of another lane, the two do not fit one batch, or its codec
    /// refuses it, what was laid is let go of and the message goes as with nothing laid. The CONTROL is
    /// the message after each. Turned red by a message sent apart from what lies ahead of it, by one laid
    /// that leaves with another lane's, or by a number taken by what did not leave
    /// (`PlaceState::push_behind`).
    #[test]
    #[cfg(wz_lays_ahead)]
    fn what_is_laid_ahead_leaves_with_the_next_message_of_its_lane_or_not_at_all() {
        const AHEAD: &[u8] = b"ahead";
        let long: &'static [u8] = &[b'l'; 60];
        let joined = [AHEAD, &frame(true, 0, &[b"a"])].concat();
        for (reliable, bytes, first) in [
            (true, b"a".as_slice(), joined),
            (false, b"a", frame(false, 0, &[b"a"])),
            (true, long, frame(true, 0, &[long])),
        ] {
            let socket = Socket::with_room(8);
            let mut place = place(64, false);
            assert!(place.lay_ahead(&socket, Priority::DEFAULT, true, AHEAD));
            assert!(!place.is_empty() && socket.seen().is_empty());
            assert_eq!(advertised(&place), (0, 0), "nothing laid takes a number");
            let pushed = push(&mut place, &socket, message(reliable, true), bytes);
            assert_eq!(pushed, PushOutcome::Pushed);
            assert!(place.is_empty());
            let pushed = push(&mut place, &socket, message(reliable, true), b"b");
            assert_eq!(pushed, PushOutcome::Pushed);
            let next = frame(reliable, 1, &[b"b"]);
            assert_eq!(socket.seen(), [first, next], "{reliable}, {}", bytes.len());
        }

        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        assert!(place.lay_ahead(&socket, Priority::DEFAULT, true, AHEAD));
        let refuses = |_: &mut Layout<'_>| Err(CodecError::InvalidUtf8);
        let refused = place.push(
            &socket,
            message(true, false),
            WireWriter::new(&refuses),
            &waits(0),
        );
        assert_eq!(refused, Ok(PushOutcome::Refused(CodecError::InvalidUtf8)));
        assert!(place.is_empty() && socket.seen().is_empty());
        let pushed = push(&mut place, &socket, message(true, false), b"a");
        assert_eq!(pushed, PushOutcome::Pushed);
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
    }

    /// What is laid ahead is laid in the bytes of a whole batch, as the message behind it is not known yet,
    /// and taken back gives them back. Turned red by bytes claimed for a frame, which a lender bounds by
    /// the message it was told of last (`PlaceState::lay_ahead`).
    #[test]
    #[cfg(wz_lays_ahead)]
    fn what_is_laid_ahead_has_the_bytes_of_a_whole_batch() {
        let socket = Socket::with_room(8);
        let mut place = SendPlace::<_>::new(Lender::new(true), limits(64), false);
        assert!(place.lay_ahead(&socket, Priority::DEFAULT, true, b"ahead"));
        assert_eq!(place.lend.wants, [(BatchKind::Batch, 64)]);
        place.take_back_ahead(&socket);
        assert_eq!(place.lend.releases, 1);
        let pushed = push(&mut place, &socket, message(true, false), b"a");
        assert_eq!(pushed, PushOutcome::Pushed);
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
    }

    /// What no message came behind is taken back, and the next goes alone; nothing is laid twice, nor
    /// more than a batch holds. Turned red by one that stays for a later message
    /// (`SendPlace::take_back_ahead`), or by one laid behind another (`PlaceState::lay_ahead`).
    #[test]
    #[cfg(wz_lays_ahead)]
    fn what_is_laid_ahead_is_taken_back_where_nothing_follows_it() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        place.take_back_ahead(&socket);
        assert!(!place.lay_ahead(&socket, Priority::DEFAULT, true, &[0; 65]));
        assert!(place.is_empty());
        assert!(place.lay_ahead(&socket, Priority::DEFAULT, true, b"ahead"));
        assert!(!place.lay_ahead(&socket, Priority::DEFAULT, true, b"again"));
        place.take_back_ahead(&socket);
        assert!(place.is_empty() && socket.seen().is_empty());
        let pushed = push(&mut place, &socket, message(true, false), b"a");
        assert_eq!(pushed, PushOutcome::Pushed);
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
    }

    /// A body its codec refuses is answered so, nothing of it leaves and it takes no number: the
    /// next message takes the number it would have. Turned red by a refusal that spends a number
    /// or sends a header.
    #[test]
    fn a_body_its_codec_refuses_takes_no_number_and_sends_nothing() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        let refuses = |_: &mut Layout<'_>| Err(CodecError::InvalidUtf8);
        assert_eq!(
            place.push(
                &socket,
                message(true, false),
                WireWriter::new(&refuses),
                &waits(0)
            ),
            Ok(PushOutcome::Refused(CodecError::InvalidUtf8))
        );
        assert!(socket.seen().is_empty());
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
    }

    /// Under the hold, a datagram the full socket refuses is kept in the batch and the message is
    /// answered sent; the JOIN states the kept frame's own number; a message behind it with no
    /// wait finds no room, is congested and takes no number; once the socket has room the kept
    /// datagram leaves first. Turned red by a refused datagram dropped, a JOIN that states the
    /// number past the kept frame, or a message that overtakes it.
    #[test]
    #[cfg(wz_place_keeps)]
    fn a_refused_datagram_is_kept_and_leaves_first() {
        let socket = Socket::with_room(0);
        let mut place = place(64, true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert!(place.holds());
        assert!(socket.seen().is_empty());
        assert_eq!(advertised(&place).0, 0, "the kept frame's own number");

        assert_eq!(
            push(&mut place, &socket, message(false, true), b"b"),
            PushOutcome::Congested
        );
        assert_eq!(
            place.next_sn(Priority::DEFAULT, false),
            0,
            "no number taken"
        );
        assert!(place.offer_held(&socket), "CONTROL: still refused");

        socket.room.set(2);
        assert_eq!(
            push(&mut place, &socket, message(false, true), b"b"),
            PushOutcome::Pushed
        );
        assert!(!place.holds());
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"a"]), frame(false, 0, &[b"b"])]
        );
        assert_eq!(socket.given_up.get(), 0);
    }

    /// Under the hold, a message behind the kept datagram waits for room within its own wait: one
    /// wait of the host that frees room lets the kept datagram out and the message behind it.
    /// Turned red by a message that waits for nothing, or waits past its wait.
    #[test]
    #[cfg(wz_place_keeps)]
    fn a_message_behind_a_kept_datagram_waits_within_its_wait() {
        let socket = Socket::with_room(0);
        let mut place = SendPlace::new(OwnBatch::new(vec![0; 64]), limits(64), true);
        let waits = waits(500);
        assert_eq!(
            push_within(&mut place, &socket, message(true, false), b"a", &waits),
            PushOutcome::Pushed
        );
        socket.frees.set(2);
        assert_eq!(
            push_within(&mut place, &socket, message(false, true), b"b", &waits),
            PushOutcome::Pushed
        );
        assert_eq!(socket.waits.get(), 1);
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"a"]), frame(false, 0, &[b"b"])]
        );
    }

    /// Without the hold, a datagram the full socket refuses is waited on until it leaves, where
    /// its message may wait; one whose message may not wait is given up, its number the next one's, and
    /// its push answered congested. Turned red by a datagram kept without the hold, one waited on by
    /// a message that may not wait, one given up answered pushed, or a number taken for it.
    #[test]
    fn without_the_hold_a_full_socket_is_waited_on_or_given_up() {
        let socket = Socket::with_room(0);
        socket.frees.set(1);
        let mut place = place(64, false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert!(!place.holds());
        assert_eq!(socket.waits.get(), 1);
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);

        assert_eq!(
            push(&mut place, &socket, message(false, true), b"b"),
            PushOutcome::Congested
        );
        assert_eq!(
            socket.waits.get(),
            1,
            "a message with no wait waits for nothing"
        );
        assert_eq!(socket.given_up.get(), 1);
        assert_eq!(socket.seen().len(), 1);
        assert_eq!(
            place.next_sn(Priority::DEFAULT, false),
            0,
            "it took no number"
        );
    }

    /// A send the stack failed, and one on a closed socket, gives its datagram up and keeps
    /// nothing, even where the place keeps what the socket refuses, and its message is answered
    /// lost; the next message leaves in a frame of its own, the first its peer reads of the channel.
    /// Turned red by a failed or closed datagram kept for the next write, answered as one that left,
    /// or numbered.
    #[test]
    #[cfg(wz_place_keeps)]
    fn a_failed_or_closed_send_keeps_nothing() {
        let socket = Socket::with_room(8);
        socket.fail.set(true);
        let mut place = place(64, true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Lost
        );
        assert_eq!(socket.given_up.get(), 1);
        assert!(!place.holds());

        socket.fail.set(false);
        socket.closed.set(true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Lost
        );
        assert_eq!(socket.given_up.get(), 2);
        assert!(!place.holds());

        socket.closed.set(false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"c"),
            PushOutcome::Pushed
        );
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"c"])],
            "numbered as nothing before it left"
        );
    }

    /// A push answers the loss of each batch it handed its link and no other: its own frame, one a
    /// message ahead of it left open and any fragment of its chain. The next push answers its own
    /// batch alone. The CONTROLS are the batches that are not lost: one the place keeps for its
    /// link, and one given up for want of room. Turned red by a loss answered as sent, one a later
    /// push answers again, or a want of room answered as a loss.
    #[test]
    fn a_push_answers_the_loss_of_the_batches_it_handed_its_link() {
        let socket = Socket::with_room(8);
        socket.fail_offers.borrow_mut().push(0);
        let mut alone = place(64, false);
        assert_eq!(
            push(&mut alone, &socket, message(true, false), b"a"),
            PushOutcome::Lost,
            "its own frame"
        );
        assert_eq!(
            push(&mut alone, &socket, message(true, false), b"b"),
            PushOutcome::Pushed,
            "the next push answers its own"
        );

        #[cfg(feature = "transport-batching")]
        {
            let socket = Socket::with_room(8);
            socket.fail_offers.borrow_mut().push(0);
            let mut window = place(8, false);
            window.batch_start();
            for (bytes, answered) in [
                (b"abcd", PushOutcome::Pushed),
                (b"efgh", PushOutcome::Lost),
                (b"ijkl", PushOutcome::Pushed),
            ] {
                assert_eq!(
                    push(&mut window, &socket, message(true, false), bytes),
                    answered,
                    "{bytes:?}: the frame it sent ahead of its own"
                );
            }
        }

        #[cfg(feature = "transport-fragmentation")]
        {
            const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
            for lost in 0..2 {
                let socket = Socket::with_room(16);
                socket.fail_offers.borrow_mut().push(lost);
                let mut chain = place(24, false);
                assert_eq!(
                    push(&mut chain, &socket, message(true, false), LONG),
                    PushOutcome::Lost,
                    "fragment {lost}"
                );
                assert_eq!(
                    push(&mut chain, &socket, message(true, false), LONG),
                    PushOutcome::Pushed,
                    "the next chain"
                );
            }
        }

        #[cfg(wz_place_keeps)]
        {
            let full = Socket::with_room(0);
            let mut keeps = place(64, true);
            assert_eq!(
                push(&mut keeps, &full, message(true, false), b"a"),
                PushOutcome::Pushed,
                "CONTROL: the place keeps it"
            );
            assert!(keeps.holds());
        }
        let full = Socket::with_room(0);
        let mut gives_up = place(64, false);
        assert_eq!(
            push(&mut gives_up, &full, message(false, true), b"a"),
            PushOutcome::Congested,
            "given up for want of room, which is no loss"
        );
        assert_eq!(full.given_up.get(), 1);
    }

    /// A flush answers whether its link failed the batch it sent, once, and one that has nothing
    /// to send, or whose batch left, answers no loss. Turned red by a flush that answers every
    /// batch as sent, or that answers the loss of a batch an earlier write sent.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_flush_answers_the_loss_of_what_it_sent() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        place.batch_start();
        for (fails, lost) in [(true, true), (false, false)] {
            socket.fail.set(fails);
            assert_eq!(
                push(&mut place, &socket, message(true, false), b"a"),
                PushOutcome::Pushed,
                "it waits in the window"
            );
            assert_eq!(place.flush(&socket, 1_000), lost, "its link fails: {fails}");
            assert!(!place.flush(&socket, 1_000), "nothing left to send");
        }
        socket.fail.set(true);
        let express = PlaceMessage {
            express: true,
            ..message(true, false)
        };
        assert_eq!(push(&mut place, &socket, express, b"b"), PushOutcome::Lost);
        assert!(!place.flush(&socket, 1_000), "the push answered it");
    }

    /// The socket of [`Socket`] reached through a wire that tells its sender no loss, as a
    /// group's does.
    struct Untelling<'s>(&'s Socket);

    impl PlaceWire for Untelling<'_> {
        const TELLS_LOSS: bool = false;

        fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
            self.0.offer(datagram, priority, reliable)
        }

        fn wait_room(&self, wait_us: u64) -> Waited {
            self.0.wait_room(wait_us)
        }

        fn ended(&self) -> bool {
            self.0.ended()
        }

        fn gave_up(&self, bytes: usize) {
            self.0.gave_up(bytes);
        }
    }

    /// A wire that tells no loss is answered none: a push whose datagram the stack failed is
    /// answered as one that left, and a flush of a failed batch as no loss, while the datagram is
    /// given up all the same. The CONTROL is the same push through the wire that tells, answered
    /// lost. Turned red by a place that records or answers a loss its wire tells no one
    /// (`PlaceState::lose`, `PlaceState::pushed`, `SendPlace::flush`).
    #[test]
    fn a_wire_that_tells_no_loss_is_answered_none() {
        let socket = Socket::with_room(8);
        socket.fail.set(true);
        let mut control = place(64, false);
        assert_eq!(
            push(&mut control, &socket, message(true, false), b"a"),
            PushOutcome::Lost,
            "CONTROL: the wire that tells"
        );

        let untelling = Untelling(&socket);
        let mut place = place(64, false);
        let body = body(b"a");
        assert_eq!(
            place
                .push(
                    &untelling,
                    message(true, false),
                    WireWriter::new(&body),
                    &waits(0)
                )
                .expect("no chain is refused"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.given_up.get(), 2, "each failed datagram given up");

        #[cfg(feature = "transport-batching")]
        {
            place.batch_start();
            assert_eq!(
                place
                    .push(
                        &untelling,
                        message(true, false),
                        WireWriter::new(&body),
                        &waits(0)
                    )
                    .expect("no chain is refused"),
                PushOutcome::Pushed,
                "it waits in the window"
            );
            assert!(
                !place.flush(&untelling, 1_000),
                "its failed batch answers no loss"
            );
            assert_eq!(socket.given_up.get(), 3);
        }
    }

    /// A batch its socket never takes is waited on for no longer than its sender may wait, and
    /// given up once: a push for its message's own wait, a flush for the one it states, each told
    /// room it does not find as each finds none at once. Turned red by a send that waits until its
    /// socket takes the batch, which never returns here.
    #[test]
    fn a_batch_its_socket_never_takes_is_given_up_within_its_wait() {
        for (tells_room, waited) in [(false, 1), (true, 5)] {
            let socket = Socket::with_room(0);
            socket.tells_room.set(tells_room);
            let mut place = place(64, false);
            let a = body(b"a");
            assert_eq!(
                place.push(&socket, message(true, true), WireWriter::new(&a), &waits(5)),
                Ok(PushOutcome::Congested)
            );
            assert_eq!((socket.waits.get(), socket.given_up.get()), (waited, 1));

            #[cfg(feature = "transport-batching")]
            {
                place.batch_start();
                assert_eq!(
                    place.push(&socket, message(true, true), WireWriter::new(&a), &waits(5)),
                    Ok(PushOutcome::Pushed),
                    "it waits in the window"
                );
                assert!(!place.flush(&socket, 5), "given up, which is no loss");
                let both = (2 * waited, 2);
                assert_eq!((socket.waits.get(), socket.given_up.get()), both);
            }
            assert!(socket.seen().is_empty());
        }
    }

    /// A batch let go for want of room whose messages were answered as sent is lost to the flush, and
    /// to the wire where a push behind it sent it, where that wire says no one offers them again. The
    /// push behind it is congested, its message its sender's to offer again or to count and none of
    /// the batch's loss, as one is whose own frame was let go. CONTROL: a wire whose holder counts
    /// what the place gave up is told no loss. Turned red by a batch answered as sent that is given
    /// up as its sender's own (`PlaceState::answered_given_up`), or by the message behind it counted
    /// lost with it.
    #[cfg(all(wz_room_let_go, feature = "transport-batching"))]
    #[test]
    fn a_batch_answered_as_sent_and_let_go_for_room_is_lost_where_no_one_offers_it_again() {
        for loses in [false, true] {
            let socket = Socket::with_room(8);
            socket.loses_let_go.set(loses);
            for flushed in [true, false] {
                let mut place = place(16, false);
                place.batch_start();
                socket.lets_go.set(false);
                assert_eq!(
                    push(&mut place, &socket, message(true, false), b"told"),
                    PushOutcome::Pushed,
                    "CONTROL: it waits in the window"
                );
                socket.lets_go.set(true);
                if flushed {
                    assert_eq!(place.flush(&socket, 0), loses);
                } else {
                    let past = push(&mut place, &socket, message(true, false), b"past the batch");
                    assert_eq!(past, PushOutcome::Congested);
                }
            }
            assert_eq!(socket.ahead.get(), usize::from(loses), "the push's");
            #[cfg(feature = "link-loss-count")]
            assert_eq!(
                socket.lost.get(),
                2,
                "the message of each batch, and no other"
            );
            let mut place = place(64, false);
            assert_eq!(
                push(&mut place, &socket, message(true, false), b"own"),
                PushOutcome::Congested
            );
            assert_eq!(socket.given_up.get(), 3, "one datagram each time");
            assert!(socket.seen().is_empty(), "CONTROL: none left");
        }
    }

    /// A window's batch whose link has no room for it stays open until the wait of what it holds is
    /// over: the drop's where all of it may be dropped, the blocking one's where a message of it may
    /// not, and neither past what its caller allows it. It is then lost, each message counted once,
    /// and says whether one of them may not be dropped. So in a place that keeps what its link refused
    /// too, which holds none of it. Turned red by a window answered whole whose batch the place keeps.
    #[cfg(all(wz_room_let_go, feature = "transport-batching"))]
    #[test]
    fn a_windows_batch_waits_for_its_room_as_its_messages_do() {
        use super::WindowSent;

        const DROP: u64 = 5;
        const BLOCK: u64 = 1_000_000;
        let ways = [
            (false, u64::MAX, DROP),
            (true, u64::MAX, BLOCK),
            (true, 100, 100),
            (false, 1, 1),
        ];
        // Held first by a flush no caller comes back for, or refused to the window's own.
        for ((blocks, at_most, wait), (keeps, held)) in ways.iter().flat_map(|way| {
            [(false, false), (true, false), (true, true)].map(|keeps| (*way, keeps))
        }) {
            let socket = Socket::with_room(8);
            socket.lets_go.set(true);
            socket.waits_apart.set(true);
            socket.loses_let_go.set(true);
            let mut place = place(64, keeps);
            place.batch_start();
            for droppable in [true, !blocks, true] {
                let pushed = push(&mut place, &socket, message(true, droppable), b"told");
                assert_eq!(pushed, PushOutcome::Pushed, "CONTROL: the window holds it");
            }
            let queue = waits(DROP);
            #[cfg(wz_place_keeps)]
            if held {
                let sent = place.flush_within(&socket, &mut BatchWait::keep());
                assert_eq!(sent, WindowSent::WHOLE, "CONTROL: the place has it");
                assert!(place.state.held, "CONTROL");
            }
            #[cfg(not(wz_place_keeps))]
            let _ = held;
            let mut flush = |spent| {
                let mut wait = BatchWait::of_queue(&queue, spent).within(at_most);
                place.flush_within(&socket, &mut wait)
            };
            let kept = [flush(0), flush(wait - 1)];
            assert_eq!(kept, [WindowSent::kept(blocks); 2], "of {wait} us");
            assert_eq!(flush(wait), WindowSent::lost(blocks), "of {wait} us");
            #[cfg(feature = "link-loss-count")]
            assert_eq!(socket.lost.get(), 3);
            assert_eq!(socket.waits.get(), 0, "its caller waits, and not the place");
        }
    }

    /// A droppable message that turns out a batch its link has no room for, whose own wait is spent,
    /// gives up one that may be dropped as it may, and leaves one that may not where it was, whole and
    /// in the order it was written: the message is congested either way, and the batch leaves at the
    /// next flush with room. A blocking message gives up both (`BatchWait::of_push`).
    #[cfg(all(wz_room_let_go, feature = "transport-batching"))]
    #[test]
    fn a_droppable_message_gives_up_no_batch_that_may_not_be_dropped() {
        let ways = [
            (false, true, true),
            (true, true, false),
            (false, false, false),
        ];
        // In a place that keeps what its link refused as in one that does not.
        for ((held_droppable, own_droppable, leaves), keeps) in ways
            .iter()
            .flat_map(|way| [false, true].map(|keeps| (*way, keeps)))
        {
            let socket = Socket::with_room(8);
            socket.lets_go.set(true);
            socket.waits_apart.set(true);
            socket.loses_let_go.set(true);
            let mut place = place(16, keeps);
            place.batch_start();
            let pushed = push(&mut place, &socket, message(true, held_droppable), b"told");
            assert_eq!(pushed, PushOutcome::Pushed, "CONTROL: the window holds it");
            let late = body(b"past the batch");
            let queue = waits(5);
            let pushed = place.push_riding(
                &socket,
                message(true, own_droppable),
                WireWriter::new(&late),
                ALONE,
                &mut PushDeadline::spent(own_droppable, &queue),
            );
            assert_eq!(pushed, Ok(PushOutcome::Congested));
            socket.lets_go.set(false);
            assert!(!place.flush(&socket, 0), "nothing more is lost");
            let left = if leaves {
                vec![frame(true, 0, &[b"told"])]
            } else {
                vec![]
            };
            assert_eq!(socket.seen(), left);
            #[cfg(feature = "link-loss-count")]
            assert_eq!(socket.lost.get(), u32::from(!leaves));
        }
    }

    /// A message sent at once waits for nothing, whatever its wait: behind a kept datagram it is
    /// congested with no wait of the host, and without the hold a full socket gives its datagram
    /// up rather than wait on it. The CONTROL is the same message pushed within its wait, which
    /// waits. Turned red by a reply that waits inside the wait its senders wait with.
    #[test]
    #[cfg(wz_place_keeps)]
    fn a_message_sent_at_once_waits_for_nothing() {
        let socket = Socket::with_room(0);
        socket.frees.set(1);
        let mut kept = place(64, true);
        assert_eq!(
            push(&mut kept, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        let b = body(b"b");
        let no_wait = waits(0);
        assert_eq!(
            kept.push_at_once(&socket, message(true, false), WireWriter::new(&b), &no_wait),
            Ok(PushOutcome::Congested)
        );
        assert_eq!(socket.waits.get(), 0);

        let socket = Socket::with_room(0);
        socket.frees.set(1);
        let mut waits = place(64, false);
        assert_eq!(
            waits.push_at_once(&socket, message(true, false), WireWriter::new(&b), &no_wait),
            Ok(PushOutcome::Congested)
        );
        assert_eq!((socket.waits.get(), socket.given_up.get()), (0, 1));
        assert_eq!(
            push(&mut waits, &socket, message(true, false), b"c"),
            PushOutcome::Pushed
        );
        assert_eq!(
            socket.waits.get(),
            1,
            "CONTROL: a push within its wait waits"
        );
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"c"])],
            "the one given up took no number"
        );
    }

    /// A transport message leaves behind the kept datagram, which is offered first, and not at
    /// all while it is still refused. Turned red by a JOIN that overtakes the kept frame.
    #[test]
    #[cfg(wz_place_keeps)]
    fn an_unframed_datagram_leaves_behind_the_kept_one() {
        let socket = Socket::with_room(0);
        let mut place = place(64, true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert!(!place.send_unframed(&socket, b"join", &mut BatchWait::up_to(1_000)));
        assert!(socket.seen().is_empty());

        socket.room.set(2);
        assert!(place.send_unframed(&socket, b"join", &mut BatchWait::up_to(1_000)));
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"]), b"join".to_vec()]);
    }

    /// A compressing group's transport message leaves in a batch of its own, behind a clear
    /// `BatchHeader` where lz4 does not shorten it, the bytes upstream's group link writes for it;
    /// a plain group's leaves as it is written (CONTROL). Turned red by a Close or a JOIN a
    /// compressing group sends bare, which its members drop.
    #[cfg(feature = "transport-compression")]
    #[test]
    fn a_compressing_groups_unframed_datagram_leaves_as_a_batch() {
        let close = [crate::wire_const::T_MID_CLOSE, 0x00];
        let socket = Socket::with_room(2);
        let mut plain = place(64, false);
        assert!(plain.send_unframed(&socket, &close, &mut BatchWait::up_to(1_000)));
        let compresses = GroupTxLimits {
            compresses: true,
            ..limits(64)
        };
        let mut compressing = SendPlace::new(OwnBatch::new(vec![0; 256]), compresses, false);
        assert!(compressing.send_unframed(&socket, &close, &mut BatchWait::up_to(1_000)));
        assert_eq!(
            socket.seen(),
            [
                close.to_vec(),
                [0x00, crate::wire_const::T_MID_CLOSE, 0x00].to_vec()
            ]
        );
    }

    /// In the batch window, messages of one lane join one frame; a message of another lane sends
    /// it and opens its own; an express message leaves with the frame it joins; the JOIN states
    /// an open frame's own number; a message the open frame has no room for sends it and opens
    /// the next. Turned red by a window that sends each message alone, mixes lanes in a frame, or
    /// keeps an express message.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn in_the_window_a_lane_shares_one_frame() {
        let socket = Socket::with_room(8);
        let mut place = place(8, false);
        place.batch_start();
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"ab"),
            PushOutcome::Pushed
        );
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"cd"),
            PushOutcome::Pushed
        );
        assert!(socket.seen().is_empty());
        assert_eq!(advertised(&place).0, 0, "the open frame's own number");

        assert_eq!(
            push(&mut place, &socket, message(false, true), b"e"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen(), [frame(true, 0, &[b"ab", b"cd"])]);

        let express = PlaceMessage {
            express: true,
            ..message(false, true)
        };
        assert_eq!(
            push(&mut place, &socket, express, b"f"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen()[1], frame(false, 0, &[b"e", b"f"]));

        assert_eq!(
            push(&mut place, &socket, message(true, false), b"ghij"),
            PushOutcome::Pushed
        );
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"klmn"),
            PushOutcome::Pushed
        );
        assert_eq!(
            socket.seen()[2],
            frame(true, 1, &[b"ghij"]),
            "the full frame left"
        );
        place.batch_stop(&socket, &mut BatchWait::up_to(1_000));
        assert_eq!(socket.seen()[3], frame(true, 2, &[b"klmn"]));
        assert_eq!(advertised(&place), (3, 1));
    }

    /// The frame a window holds open takes its number as its link takes it: until then the lane's next
    /// is its own, a frame sent behind it is numbered past it, and one the link failed leaves it to
    /// the next. Turned red by a number taken as the frame opens, or by one of a frame that did not
    /// leave (`PlaceState::settle`).
    #[cfg(feature = "transport-batching")]
    #[test]
    fn an_open_frame_takes_its_number_as_its_link_takes_it() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let socket = Socket::with_room(8);
        // A place of one conduit, as a link's is.
        let mut place = SendPlace::<_, 1>::numbered(
            OwnBatch::new(vec![0; 256]),
            crate::sn::ConduitSn::new(0, mask_from_res(0x02)),
            limits(64),
            false,
        );
        let open = |place: &mut SendPlace<OwnBatch<Vec<u8>>, 1>, bytes: &'static [u8]| {
            let deadline = PushDeadline::new(false, &waits(0));
            let body = body(bytes);
            assert_eq!(
                place.push_riding(
                    &socket,
                    message(true, false),
                    WireWriter::new(&body),
                    windowed,
                    &mut { deadline }
                ),
                Ok(PushOutcome::Pushed)
            );
        };
        open(&mut place, b"a");
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0, "still to leave");
        #[cfg(wz_close_asks)]
        assert_eq!(place.next_behind(mask_from_res(0x02), true), 1);
        socket.fail.set(true);
        assert!(place.flush(&socket, 1_000), "CONTROL: its link failed it");
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0);
        socket.fail.set(false);
        open(&mut place, b"b");
        assert!(!place.flush(&socket, 1_000));
        assert_eq!(socket.seen(), [frame(true, 0, &[b"b"])]);
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 1);
        #[cfg(wz_close_asks)]
        assert_eq!(place.next_behind(mask_from_res(0x02), true), 1);
    }

    /// A fragment the place keeps takes its number as it leaves, as a frame does, and is no frame a
    /// message joins: until then the lane's next is its own, and a frame sent behind it is numbered
    /// past it on its channel alone. Turned red by a fragment told as an open frame
    /// (`SendPlace::open_frame`), by one behind it numbered as though none were held
    /// (`SendPlace::next_behind`), or by one that leaves with no number taken
    /// (`PlaceState::fragment_left`).
    #[cfg(all(feature = "transport-fragmentation", wz_place_keeps))]
    #[test]
    fn a_kept_fragment_takes_its_number_as_it_leaves() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let socket = Socket::with_room(0);
        let mut place = SendPlace::<_, 1>::numbered(
            OwnBatch::new(vec![0; 256]),
            crate::sn::ConduitSn::new(0, mask_from_res(0x02)),
            limits(24),
            true,
        );
        let long = body(LONG);
        assert_eq!(
            place.push(
                &socket,
                message(true, true),
                WireWriter::new(&long),
                &waits(0)
            ),
            Ok(PushOutcome::Congested)
        );
        assert!(place.holds(), "CONTROL: the first fragment is kept");
        assert_eq!(place.open_frame(), None);
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0, "still to leave");
        #[cfg(wz_close_asks)]
        {
            assert_eq!(place.next_behind(mask_from_res(0x02), true), 1);
            assert_eq!(place.next_behind(mask_from_res(0x02), false), 0);
        }
        socket.room.set(8);
        assert!(!place.offer_held(&socket));
        assert_eq!(socket.seen()[0][1], 0, "it left on the number it had");
        assert_ne!(place.next_sn(Priority::DEFAULT, true), 0);
    }

    /// The batch of a window answered as one is given back to its sender where the link has no room
    /// for it: as a message fills it, which is then not written, and as the window ends. Nothing of it
    /// is counted lost, and the frame said again takes the number it had. Turned red by a batch of
    /// such a window sent as any other (`PlaceState::send_told`), or a number taken for one that did
    /// not leave (`PlaceState::left`).
    #[cfg(wz_told_window)]
    #[test]
    fn a_told_window_gives_its_batch_back_where_there_is_no_room() {
        let socket = Socket::with_room(1);
        let mut place = place(8, false);
        let windowed = PlaceRide {
            in_window: true,
            reserved: false,
        };
        let say = |place: &mut Place, bytes| {
            let mut deadline = PushDeadline::probe(false, &waits(0));
            deadline.rides_told(false);
            let body = body(bytes);
            place
                .push_riding(
                    &socket,
                    message(true, false),
                    WireWriter::new(&body),
                    windowed,
                    &mut deadline,
                )
                .expect("no chain is refused")
        };
        assert_eq!(say(&mut place, b"abcd"), PushOutcome::Pushed);
        assert_eq!(say(&mut place, b"efgh"), PushOutcome::Pushed);
        assert_eq!(socket.seen(), [frame(true, 0, &[b"abcd"])]);
        assert_eq!(say(&mut place, b"ijkl"), PushOutcome::Congested, "filled");
        assert_eq!(advertised(&place).0, 1, "the number of the frame refused");
        assert_eq!(place.flush_told(&socket), PushOutcome::Pushed, "none open");

        assert_eq!(say(&mut place, b"ef"), PushOutcome::Pushed);
        assert_eq!(say(&mut place, b"gh"), PushOutcome::Pushed);
        assert_eq!(place.flush_told(&socket), PushOutcome::Congested, "ended");
        assert_eq!(advertised(&place).0, 1);
        #[cfg(feature = "link-loss-count")]
        assert_eq!(socket.lost.get(), 0, "its sender says it again");
        assert_eq!(socket.waits.get(), 0);

        socket.room.set(1);
        assert_eq!(say(&mut place, b"ef"), PushOutcome::Pushed);
        assert_eq!(say(&mut place, b"gh"), PushOutcome::Pushed);
        assert_eq!(place.flush_told(&socket), PushOutcome::Pushed);
        assert_eq!(socket.seen()[1], frame(true, 1, &[b"ef", b"gh"]));
        assert_eq!(advertised(&place).0, 2);
    }

    /// A turn of one frame sends the frame its messages fill and refuses the message that fills it,
    /// though the link has room for more: nothing of that message leaves or stays open, and its sender
    /// says it first in its next turn. Turned red by a turn that opens a frame for that message
    /// (`PushDeadline::rides_turn`).
    #[cfg(wz_told_window)]
    #[test]
    fn a_told_turn_is_of_one_frame() {
        let socket = Socket::with_room(8);
        let mut place = place(8, false);
        let windowed = PlaceRide {
            in_window: true,
            reserved: false,
        };
        let say = |place: &mut Place, bytes| {
            let mut deadline = PushDeadline::probe(false, &waits(0));
            deadline.rides_told(true);
            let body = body(bytes);
            place
                .push_riding(
                    &socket,
                    message(true, false),
                    WireWriter::new(&body),
                    windowed,
                    &mut deadline,
                )
                .expect("no chain is refused")
        };
        assert_eq!(say(&mut place, b"ab"), PushOutcome::Pushed);
        assert_eq!(say(&mut place, b"cd"), PushOutcome::Pushed);
        assert_eq!(say(&mut place, b"efgh"), PushOutcome::Congested, "filled");
        assert_eq!(socket.seen(), [frame(true, 0, &[b"ab", b"cd"])]);
        assert_eq!(place.flush_told(&socket), PushOutcome::Pushed, "none open");
        assert_eq!(socket.seen().len(), 1);

        assert_eq!(say(&mut place, b"efgh"), PushOutcome::Pushed);
        assert_eq!(place.flush_told(&socket), PushOutcome::Pushed);
        assert_eq!(socket.seen()[1], frame(true, 1, &[b"efgh"]));
    }

    /// A message past the whole batch leaves as a chain of fragments, each a datagram of its own,
    /// numbered in a row on its channel, the last carrying the message's end. Turned red by a
    /// chain that skips or reuses a number, or a message past the batch that is refused.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_message_past_the_batch_leaves_as_fragments_in_a_row() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let socket = Socket::with_room(16);
        let mut place = place(24, false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), LONG),
            PushOutcome::Pushed
        );
        let seen = socket.seen();
        assert!(seen.len() > 2, "a chain, not one frame: {}", seen.len());
        for (sn, fragment) in seen.iter().enumerate() {
            assert_eq!(fragment[0] & 0x1f, T_MID_FRAGMENT);
            assert_eq!(usize::from(fragment[1]), sn);
            assert!(fragment.len() <= 24);
        }
        assert!(seen.last().is_some_and(|last| last.ends_with(b"GHIJ")));
        assert_eq!(advertised(&place).0, seen.len() as u64);
    }

    /// A chain is numbered on the ring its sender stated last, across the end of it, whatever ring
    /// the place was made on. Turned red by a chain that walks the ring of the place's own limits,
    /// which numbers the fragment after the ring's last one past it.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_is_numbered_on_the_ring_its_sender_stated() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let ring = mask_from_res(0);
        let socket = Socket::with_room(16);
        let mut place = place(24, false);
        assert_ne!(ring, limits(24).sn_mask, "CONTROL: made on another ring");
        place.frame_by(24, ring);
        place.start_at(0x7e);
        assert_eq!(
            push(&mut place, &socket, message(true, false), LONG),
            PushOutcome::Pushed
        );
        let numbers: Vec<u8> = socket.seen().iter().map(|fragment| fragment[1]).collect();
        assert_eq!(numbers[..3], [0x7e, 0x7f, 0], "{numbers:?}");
    }

    /// The batch ends where its budget does, to the byte: a message that fills it leaves as one
    /// frame of the whole batch, its last field a VLE of the last two bytes, and one a byte longer
    /// leaves as a chain no datagram of which is past it; a message that fills the open frame joins
    /// it, and one a byte longer opens its own. Turned red by a write that is not refused where its
    /// bytes did not fit (`tx_buf::over_slice`), a batch that ends where its bytes do
    /// (`write_at`), or a layout that gives up a VLE near the end of its room.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_batch_one_byte_short_of_its_message_does_not_hold_it() {
        const BATCH: usize = 24;
        // The frame's header and its one-byte number, then the body: `fill` bytes and a VLE of two.
        let ending_on_a_vle = |fill: usize| {
            move |out: &mut Layout<'_>| {
                out.bytes(&[0x5a; BATCH][..fill]);
                out.vle(300);
                Ok(())
            }
        };
        for (past, whole) in [(0, true), (1, false)] {
            let socket = Socket::with_room(8);
            let mut place = place(BATCH, false);
            let body = ending_on_a_vle(BATCH - 2 - 2 + past);
            let pushed = place.push(
                &socket,
                message(true, false),
                WireWriter::new(&body),
                &waits(0),
            );
            assert_eq!(pushed.expect("no chain is refused"), PushOutcome::Pushed);
            let seen = socket.seen();
            assert!(seen.iter().all(|datagram| datagram.len() <= BATCH));
            if whole {
                let mut bytes = vec![0x5a; BATCH - 4];
                bytes.extend_from_slice(&[0xac, 0x02]);
                assert_eq!(seen, [frame(true, 0, &[&bytes])], "one frame of the batch");
            } else {
                assert_eq!(seen.len(), 2, "two fragments");
                assert!(seen.iter().all(|f| f[0] & 0x1f == T_MID_FRAGMENT));
            }
        }
        #[cfg(feature = "transport-batching")]
        for (past, frames) in [(0, 1), (1, 2)] {
            let socket = Socket::with_room(8);
            let mut place = place(BATCH, false);
            place.batch_start();
            let _ = push(&mut place, &socket, message(true, false), b"ab");
            let body = ending_on_a_vle(BATCH - 2 - 2 - 2 + past);
            let pushed = place.push(
                &socket,
                message(true, false),
                WireWriter::new(&body),
                &waits(0),
            );
            assert_eq!(pushed.expect("no chain is refused"), PushOutcome::Pushed);
            place.batch_stop(&socket, &mut BatchWait::up_to(1_000));
            let seen = socket.seen();
            assert_eq!(seen.len(), frames, "{past} byte(s) past the open frame");
            assert_eq!(seen[0].len(), if past == 0 { BATCH } else { 4 });
        }
    }

    /// Where the queue credits its fragments, a chain cut behind the kept fragment owes the stop
    /// fragment one number past the fragment that found no room, whose number leaves on nothing, and
    /// it leaves right behind the kept one; the numbers after it follow it. Turned red by a cut chain
    /// that ends with no stop fragment, one that leaves ahead of the kept fragment, or a stop on the
    /// number of the fragment that did not leave.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit",
        wz_place_keeps
    ))]
    #[test]
    fn a_chain_cut_behind_a_kept_fragment_owes_its_stop_fragment() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let socket = Socket::with_room(0);
        let credited = TxQueueConf {
            fragment_credit: true,
            ..waits(5)
        };
        let mut place = SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), true);
        assert_eq!(
            push_within(&mut place, &socket, message(true, true), LONG, &credited),
            PushOutcome::Congested
        );
        assert!(socket.seen().is_empty());
        assert!(place.holds(), "the first fragment is kept");
        socket.room.set(8);
        assert!(!place.offer_held(&socket));
        let stop = crate::frame_encode::build_fragment_drop_wire(2, true, None);
        let seen = socket.seen();
        assert_eq!(seen.len(), 2);
        assert_eq!(
            (seen[0][0] & 0x1f, seen[0][1]),
            (T_MID_FRAGMENT, 0),
            "the kept fragment first"
        );
        assert_eq!(seen[1], stop, "then the stop fragment, a number left out");
        assert_eq!(advertised(&place).0, 3);
    }

    /// A chain cut where its next fragment found no room ends with the stop fragment one number past
    /// that fragment's, right behind the fragment that left, though its queue credits no
    /// fragments: its peer lets go of what it staged at once, as zenoh's queue tells it of every
    /// chain cut once its first fragment left. The next message is numbered after the stop. Turned
    /// red by a stop owed only under the credit policy (`SendPlace::chain`), or a cut that gives
    /// its number back.
    #[cfg(all(feature = "transport-fragmentation", feature = "tx-fragment-credit"))]
    #[test]
    fn a_chain_cut_without_fragment_credit_still_ends_with_its_stop_fragment() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let socket = Socket::with_room(64);
        let uncredited = TxQueueConf {
            fragment_credit: false,
            ..waits(0)
        };
        let mut place = SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), false);
        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        assert_eq!(
            ride_within(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                ALONE,
                &uncredited
            ),
            Ok(PushOutcome::ChainExpired),
            "a blocking message's chain cut once some of it left is its expiry"
        );
        let stop = crate::frame_encode::build_fragment_drop_wire(2, true, None);
        let seen = socket.seen();
        assert_eq!(seen.len(), 2, "the first fragment, then the stop");
        assert_eq!(
            (seen[0][0] & 0x1f, seen[0][1]),
            (T_MID_FRAGMENT, 0),
            "the first fragment"
        );
        assert_eq!(
            seen[1], stop,
            "the stop fragment, the cut fragment's number left out"
        );
        assert_eq!(
            place.next_sn(Priority::DEFAULT, true),
            crate::sn::from_wire(3)
        );
    }

    /// How a chain of [`CUT`] ends before its last fragment leaves.
    #[cfg(feature = "transport-fragmentation")]
    #[derive(Debug, Clone, Copy)]
    enum Ends {
        /// Its link puts it down before its first fragment.
        PutDown,
        /// So many of its fragments are paid for, the first with the chain.
        #[cfg(feature = "tx-fragment-credit")]
        Paid(usize),
        /// Its encoder writes so many of its fragments and refuses the next.
        Written(usize),
        /// Its link has the room of so many of its fragments, and of the stop behind them where
        /// `stop`.
        Room { fragments: usize, stop: bool },
        /// Its socket takes so many of its fragments, and the next is given up for want of room.
        Taken(usize),
        /// Its link takes so many of its fragments, and fails the next.
        Failed(usize),
    }

    /// The message of a chain that [`Ends`] cut: several fragments of a 24-byte batch.
    #[cfg(feature = "transport-fragmentation")]
    const CUT: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";

    /// A place whose batch is 24 bytes.
    #[cfg(feature = "transport-fragmentation")]
    fn of_short_batches() -> Place {
        SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), false)
    }

    /// [`CUT`] sent on `place` as a chain that ends as `ends` says; `socket` then has room again.
    #[cfg(feature = "transport-fragmentation")]
    fn end_a_chain(place: &mut Place, socket: &Socket, ends: Ends) {
        // The frame the message does not fit is written ahead of its fragments.
        let mut refused = usize::MAX;
        socket.room.set(64);
        match ends {
            Ends::PutDown => socket.refuses_chain.set(Some(Ok(PushOutcome::Congested))),
            #[cfg(feature = "tx-fragment-credit")]
            Ends::Paid(0) => socket
                .refuses_chain
                .set(Some(Err(SendWireError::FragmentTxBudgetExhausted))),
            #[cfg(feature = "tx-fragment-credit")]
            Ends::Paid(paid) => socket.unpaid.set(paid),
            Ends::Written(fragments) => refused = fragments + 1,
            Ends::Room { fragments, stop } => {
                let mut rooms = socket.rooms.borrow_mut();
                rooms.extend(core::iter::repeat_n(LinkRoom::Free, fragments));
                rooms.push_back(LinkRoom::Congested);
                if !stop {
                    socket.room.set(fragments);
                }
            }
            Ends::Taken(fragments) => socket.room.set(fragments),
            Ends::Failed(fragments) => {
                let next = socket.lanes.borrow().len();
                socket.fail_offers.borrow_mut().push(next + fragments);
            }
        }
        let paid = TxQueueConf {
            fragment_credit: true,
            ..waits(0)
        };
        let writes = Cell::new(0);
        let whole = body(CUT);
        let body = |out: &mut Layout<'_>| {
            if writes.replace(writes.get() + 1) == refused {
                return Err(CodecError::BufferOverflow);
            }
            whole(out)
        };
        let answer = place.push_riding(
            socket,
            message(true, true),
            WireWriter::new(&body),
            ALONE,
            &mut PushDeadline::new(true, &paid),
        );
        assert_ne!(answer, Ok(PushOutcome::Pushed), "CONTROL: {ends:?} ends it");
        socket.refuses_chain.set(None);
        #[cfg(feature = "tx-fragment-credit")]
        socket.unpaid.set(0);
        socket.rooms.borrow_mut().clear();
        socket.room.set(64);
    }

    /// Every datagram `seen` is numbered behind the one before it, or leaves one number out and
    /// carries nothing: what a peer takes for a chain its sender ended, and for no loss.
    #[cfg(feature = "transport-fragmentation")]
    fn assert_no_loss_is_shown(seen: &[Vec<u8>], of: &dyn core::fmt::Debug) {
        let mut next = 0;
        for unit in seen {
            let number = unit[1];
            if number != next {
                assert_eq!(number, next + 1, "{of:?}: more than one left out: {seen:?}");
                let nothing = [true, false].map(|first| {
                    crate::frame_encode::build_fragment_wire(
                        u64::from(number),
                        &[],
                        true,
                        true,
                        first,
                        !first,
                        None,
                    )
                });
                assert!(
                    nothing.contains(unit),
                    "{of:?}: the one behind it carries some of a message: {seen:?}"
                );
            }
            next = number + 1;
        }
    }

    /// A chain none of which left owes its peer nothing, whether the channel's last one was cut or
    /// not: put down by its link before its first fragment, unpaid for, refused by its encoder, or
    /// that fragment given up for want of room or failed by its link, its message sent again leaves
    /// as it would have had nothing come before. CONTROL: that chain is of fragments. Turned red by
    /// a channel counted as cut from the chain's beginning, or by a number taken before a fragment
    /// leaves with it.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_none_of_which_left_owes_its_peer_nothing() {
        for cut in [false, true] {
            let sent = |ends: Option<Ends>| {
                let socket = Socket::with_room(64);
                let mut place = of_short_batches();
                if cut {
                    end_a_chain(&mut place, &socket, Ends::Taken(1));
                }
                let before = socket.seen().len();
                if let Some(ends) = ends {
                    end_a_chain(&mut place, &socket, ends);
                }
                assert_eq!(socket.seen().len(), before, "{ends:?}: nothing left");
                assert_eq!(
                    push(&mut place, &socket, message(true, true), CUT),
                    PushOutcome::Pushed
                );
                socket.seen()
            };
            let at_once = sent(None);
            assert!(at_once.len() > 2, "CONTROL: a chain of fragments");
            for ends in [
                Ends::PutDown,
                #[cfg(feature = "tx-fragment-credit")]
                Ends::Paid(0),
                Ends::Written(0),
                Ends::Taken(0),
                Ends::Failed(0),
            ] {
                assert_eq!(sent(Some(ends)), at_once, "{ends:?}, cut before: {cut}");
            }
        }
    }

    /// Whatever ends a chain, and whatever ends the one behind it, shows its peer no loss: the next
    /// message leaves behind the last number that left, and the next chain with one left out before
    /// a fragment that carries nothing. Turned red by a number taken for a fragment, or for the stop
    /// of a chain, that did not leave, or by a chain counted as told of whose stop did not.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn two_chains_cut_in_turn_show_their_peer_no_loss() {
        let ways = [
            Ends::PutDown,
            #[cfg(feature = "tx-fragment-credit")]
            Ends::Paid(0),
            #[cfg(feature = "tx-fragment-credit")]
            Ends::Paid(1),
            #[cfg(feature = "tx-fragment-credit")]
            Ends::Paid(2),
            Ends::Written(0),
            Ends::Written(1),
            Ends::Written(2),
            Ends::Taken(0),
            Ends::Taken(1),
            Ends::Taken(2),
            Ends::Failed(0),
            Ends::Failed(1),
            Ends::Failed(2),
            Ends::Room {
                fragments: 1,
                stop: true,
            },
            Ends::Room {
                fragments: 1,
                stop: false,
            },
            Ends::Room {
                fragments: 2,
                stop: true,
            },
            Ends::Room {
                fragments: 2,
                stop: false,
            },
        ];
        for first in ways {
            for second in ways {
                for between in [false, true] {
                    let socket = Socket::with_room(64);
                    let mut place = of_short_batches();
                    for ends in [first, second] {
                        end_a_chain(&mut place, &socket, ends);
                        if between {
                            assert_eq!(
                                push(&mut place, &socket, message(true, true), b"x"),
                                PushOutcome::Pushed
                            );
                        }
                    }
                    assert_eq!(
                        push(&mut place, &socket, message(true, true), CUT),
                        PushOutcome::Pushed
                    );
                    assert_no_loss_is_shown(&socket.seen(), &(first, second, between));
                }
            }
        }
    }

    /// A chain whose last fragment the socket refused and then failed, as the place offered it again,
    /// is one that ended short: its peer is told so ahead of the next chain. Turned red by a chain
    /// counted as whole before its last fragment left (`PlaceState::left`), which has a peer that
    /// reads no markers put the two together.
    #[cfg(all(feature = "transport-fragmentation", wz_place_keeps))]
    #[test]
    fn a_chain_whose_kept_last_fragment_fails_ends_short() {
        let unbroken = Socket::with_room(64);
        push(&mut place(24, true), &unbroken, message(true, false), CUT);
        let fragments = unbroken.seen().len();
        assert!(fragments > 2, "CONTROL: a chain of fragments");
        let socket = Socket::with_room(fragments - 1);
        let mut place = place(24, true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), CUT),
            PushOutcome::Pushed
        );
        assert!(place.holds(), "CONTROL: its last fragment is kept");
        socket.fail.set(true);
        assert!(!place.offer_held(&socket), "lost");
        socket.fail.set(false);
        socket.room.set(64);
        assert_eq!(
            push(&mut place, &socket, message(true, false), CUT),
            PushOutcome::Pushed
        );
        let seen = socket.seen();
        let end = u8::try_from(fragments).expect("a short chain");
        assert_eq!(empty_firsts(&seen), [end], "told, one number left out");
        assert_no_loss_is_shown(&seen, &fragments);
    }

    /// A chain cut behind its kept first fragment, which its link then fails, left nothing: no stop
    /// is sent, and the next message is the first its peer reads. Turned red by a stop, or a number,
    /// owed for a fragment that did not leave.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit",
        wz_place_keeps
    ))]
    #[test]
    fn a_chain_cut_behind_a_kept_fragment_that_fails_owes_no_stop() {
        let socket = Socket::with_room(0);
        let mut place = place(24, true);
        assert_eq!(
            push(&mut place, &socket, message(true, true), CUT),
            PushOutcome::Congested
        );
        assert!(place.holds(), "CONTROL: the first fragment is kept");
        socket.fail.set(true);
        assert!(!place.offer_held(&socket), "lost");
        socket.fail.set(false);
        socket.room.set(64);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"x"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen(), [frame(true, 0, &[b"x"])]);
    }

    /// The ends of a chain cut short on each channel are told one behind the other where the place
    /// keeps the first told: each once, at the number its own channel left out. Turned red by the
    /// second written over the kept first (`SendPlace::tell_cut_end`).
    #[cfg(all(wz_tells_cut, wz_place_keeps))]
    #[test]
    fn the_ends_of_two_chains_cut_short_wait_for_each_other() {
        let socket = Socket::with_room(64);
        // The second fragment of each chain, by its place among the offers.
        socket.fail_offers.borrow_mut().extend([1, 3]);
        let mut place = place(24, true);
        for reliable in [true, false] {
            let _ = ride(&mut place, &socket, message(reliable, false), LONG, ALONE);
        }
        assert_eq!(socket.seen().len(), 2, "CONTROL: each cut behind its first");
        socket.seen.borrow_mut().clear();
        socket.room.set(0);
        assert!(place.tell_cut_end(&socket, Priority::DEFAULT), "no room");
        assert!(place.holds(), "CONTROL: the first told is kept");
        socket.room.set(64);
        assert!(!place.offer_held(&socket), "it left");
        assert!(!place.tell_cut_end(&socket, Priority::DEFAULT), "both told");
        let of = |reliable| {
            crate::frame_encode::build_fragment_wire(2, &[], reliable, true, true, false, None)
        };
        assert_eq!(socket.seen(), [of(false), of(true)]);
    }

    /// A chain whose lender has no bytes for its next fragment, and none for its stop, shows its
    /// peer no loss, nor does the one behind it cut the same way. Turned red by a number taken for
    /// a stop that was lent no bytes, or by a chain counted as told of by it.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn two_chains_lent_no_bytes_in_turn_show_their_peer_no_loss() {
        for lent in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            let socket = Socket::with_room(64);
            let mut place = SendPlace::new(Lender::new(true), limits(24), false);
            for fragments in [lent.0, lent.1] {
                place.lend.lends_up_to = place.lend.claims + fragments;
                assert_eq!(
                    push(&mut place, &socket, message(true, true), CUT),
                    PushOutcome::Congested,
                    "CONTROL: {lent:?}"
                );
            }
            place.lend.lends_up_to = usize::MAX;
            assert_eq!(
                push(&mut place, &socket, message(true, true), CUT),
                PushOutcome::Pushed
            );
            assert_no_loss_is_shown(&socket.seen(), &lent);
        }
    }

    /// A chain kept for its sender behind one that was cut goes on from the numbers it was planned
    /// on, wherever it was kept, and shows its peer no loss: neither where its sender comes back
    /// with its message, nor where it comes back with another, which cuts it. Turned red by a
    /// number taken as the chain is planned, or by a kept chain that begins again.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_chain_kept_behind_one_that_was_cut_shows_its_peer_no_loss() {
        let conf = waits(0);
        for fragments in [1, 2] {
            for back_with in [LONG, b"x"] {
                let socket = Socket::with_room(64);
                let mut place = of_short_batches();
                end_a_chain(&mut place, &socket, Ends::Taken(1));
                {
                    let mut rooms = socket.rooms.borrow_mut();
                    rooms.extend(core::iter::repeat_n(LinkRoom::Free, fragments));
                    rooms.push_back(LinkRoom::Congested);
                }
                let mut by = |bytes| {
                    let deadline = PushDeadline::probe(false, &conf).of_sender(7);
                    push_by(&mut place, &socket, message(true, false), bytes, deadline)
                };
                assert_eq!(by(LONG), Ok(PushOutcome::Congested), "kept");
                assert_eq!(socket.seen().len(), 1 + fragments, "CONTROL: what left");
                assert_eq!(by(back_with), Ok(PushOutcome::Pushed));
                assert_eq!(by(LONG), Ok(PushOutcome::Pushed));
                assert_no_loss_is_shown(&socket.seen(), &(fragments, back_with));
            }
        }
    }

    /// What a chain that ended before its last fragment leaves for the next one on its channel: a
    /// number missing and then a fragment that carries nothing, on which a peer that reads no
    /// marker drops what it staged, before any fragment of the next chain: the stop of the cut
    /// where the build sends one, else a First that leads the next chain, and that First in every
    /// build where the link lost a fragment. Turned red by a next chain that begins on the number
    /// that shows the gap.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_peer_that_reads_no_markers_is_told_the_end_of_a_short_chain_before_the_next() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let stops = cfg!(feature = "tx-fragment-credit");
        for fails in [false, true] {
            let socket = Socket::with_room(64);
            if fails {
                socket.fail_offers.borrow_mut().push(1);
            } else {
                socket
                    .rooms
                    .borrow_mut()
                    .extend([LinkRoom::Free, LinkRoom::Congested]);
            }
            let mut place = SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), false);
            let mut send = || {
                ride_within(
                    &mut place,
                    &socket,
                    message(true, false),
                    LONG,
                    ALONE,
                    &waits(0),
                )
            };
            let short = send();
            if !fails {
                assert_eq!(short, Ok(PushOutcome::ChainExpired), "CONTROL: a cut chain");
            }
            let of_short = socket.seen().len();
            assert_eq!(
                of_short,
                1 + usize::from(stops && !fails),
                "CONTROL: the first fragment, and the stop of a cut"
            );
            assert_eq!(send(), Ok(PushOutcome::Pushed), "the next chain, whole");
            let seen = socket.seen();
            let numbers: Vec<u8> = seen.iter().map(|unit| unit[1]).collect();
            // One left out, whichever way the chain ended: the fragment the link failed took none.
            let after: Vec<u8> = (2..).take(seen.len() - 1).collect();
            assert_eq!(numbers, [&[0], &after[..]].concat(), "failed: {fails}");
            assert!(seen.len() > 3, "CONTROL: the next chain is of fragments");
            // The stop of a cut, or the empty First that leads the next chain.
            let stop = stops && !fails;
            assert_eq!(
                seen[1],
                crate::frame_encode::build_fragment_wire(
                    u64::from(numbers[1]),
                    &[],
                    true,
                    true,
                    !stop,
                    stop,
                    None
                ),
                "a fragment that carries nothing"
            );
            assert!(
                seen[2].len() > seen[1].len(),
                "the next chain's first fragment carries some of it"
            );
        }
    }

    /// The numbers of the units of `seen` that are a First carrying nothing, a head alone.
    #[cfg(feature = "transport-fragmentation")]
    fn empty_firsts(seen: &[Vec<u8>]) -> Vec<u8> {
        seen.iter()
            .filter(|unit| {
                **unit
                    == crate::frame_encode::build_fragment_wire(
                        u64::from(unit[1]),
                        &[],
                        true,
                        true,
                        true,
                        false,
                        None,
                    )
            })
            .map(|unit| unit[1])
            .collect()
    }

    /// A place whose last chain ended short in its second fragment, which its link failed, and the
    /// socket it wrote it to with what it wrote taken away: the end its peer is still to be told
    /// of is at number 2, past the first fragment (0) and the one left out (1): the lost one took
    /// none.
    #[cfg(feature = "transport-fragmentation")]
    fn a_place_that_owes_an_end() -> (Place, Socket) {
        let socket = Socket::with_room(64);
        socket.fail_offers.borrow_mut().push(1);
        let mut place = place(24, false);
        let _ = ride(&mut place, &socket, message(true, false), LONG, ALONE);
        assert_eq!(socket.seen().len(), 1, "CONTROL: cut behind its first");
        socket.seen.borrow_mut().clear();
        (place, socket)
    }

    /// The end of a chain cut short is told once, ahead of the next message that is a chain, and
    /// the chains behind it follow with no number missing. A chain that finds no room for that
    /// end is answered as any message with no room is and changes nothing: no number is taken and
    /// the end is told once still. Turned red by an end told ahead of every chain from there on
    /// (`PlaceState::chain` that leaves the channel owed).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn the_end_of_a_chain_cut_short_is_told_once_ahead_of_the_next() {
        for droppable in [false, true] {
            let (mut place, socket) = a_place_that_owes_an_end();
            let mut send = || ride(&mut place, &socket, message(true, droppable), LONG, ALONE);
            if droppable {
                socket.room.set(0);
                for _ in 0..2 {
                    assert_eq!(send(), Ok(PushOutcome::Congested), "no room for the end");
                }
                assert_eq!(socket.seen(), Vec::<Vec<u8>>::new(), "nothing left");
                socket.room.set(64);
            }
            assert_eq!(send(), Ok(PushOutcome::Pushed));
            assert_eq!(send(), Ok(PushOutcome::Pushed));
            let seen = socket.seen();
            assert_eq!(empty_firsts(&seen), [2], "once, droppable: {droppable}");
            let numbers: Vec<u8> = seen.iter().map(|unit| unit[1]).collect();
            let in_a_row: Vec<u8> = (2..).take(seen.len()).collect();
            assert_eq!(numbers, in_a_row, "none missing past the one left out");
        }
    }

    /// The end of a chain cut short is told with no message sent, by the walk that offers what a
    /// place keeps: at the walk that finds room and no other, and the next chain leaves with
    /// nothing ahead of it. Turned red by a walk that leaves it owed (`PlaceState::tell_end`).
    #[cfg(wz_tells_cut)]
    #[test]
    fn the_end_of_a_chain_cut_short_is_told_with_no_message_sent() {
        let (mut place, socket) = a_place_that_owes_an_end();
        socket.room.set(0);
        assert!(place.owes_cut_end());
        assert!(place.tell_cut_end(&socket, Priority::DEFAULT), "no room");
        assert_eq!(socket.seen(), Vec::<Vec<u8>>::new());
        socket.room.set(64);
        for _ in 0..2 {
            assert!(!place.tell_cut_end(&socket, Priority::DEFAULT), "told");
            assert_eq!(empty_firsts(&socket.seen()), [2]);
        }
        assert_eq!(socket.seen().len(), 1);
        assert_eq!(
            ride(&mut place, &socket, message(true, false), LONG, ALONE),
            Ok(PushOutcome::Pushed)
        );
        let seen = socket.seen();
        assert_eq!(empty_firsts(&seen), [2], "nothing ahead of the next chain");
        assert_eq!(seen[1][1], 3, "which follows it");
    }

    /// A chain that goes to its end, with room for the end of the one cut before it and none for its
    /// own first fragment, is kept for its sender, and the room its links were promised is owed it.
    /// The end was told, so none is told meanwhile, and the sender back sends the chain from its
    /// first fragment behind it, no number missing. Turned red by an end still owed once it left
    /// (`PlaceState::tell_end`).
    #[cfg(all(wz_chain_to_end, wz_tells_cut))]
    #[test]
    fn a_chain_to_its_end_behind_a_told_end_is_kept_whole() {
        let (mut place, socket) = a_place_that_owes_an_end();
        let conf = waits(0);
        let send = |place: &mut Place| {
            push_by(
                place,
                &socket,
                message(true, false),
                LONG,
                PushDeadline::to_the_end(false, &conf, false).of_sender(7),
            )
        };
        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        assert_eq!(send(&mut place), Ok(PushOutcome::Congested));
        assert!(place.room_is_owed(), "kept for its sender");
        assert_eq!(empty_firsts(&socket.seen()), [2], "CONTROL: the end left");
        assert!(!place.owes_cut_end());
        assert_eq!(send(&mut place), Ok(PushOutcome::Pushed));
        assert!(!place.room_is_owed());
        let seen = socket.seen();
        assert_eq!(empty_firsts(&seen), [2], "told once");
        assert!(seen.len() > 3, "CONTROL: a chain");
        let numbers: Vec<u8> = seen.iter().map(|unit| unit[1]).collect();
        let in_a_row: Vec<u8> = (2..).take(seen.len()).collect();
        assert_eq!(numbers, in_a_row, "none missing past the one left out");
    }

    /// A chain a sender that may not wait begins asks for the room of every fragment with no
    /// wait, blocking or droppable: a wait there would be made under the place its sender may not
    /// wait under. The CONTROL is the same blocking chain of an ordinary deadline, whose next
    /// fragments ask with the message's own wait. Turned red by a probe's deadline that takes the
    /// message's waits past its first fragment (`PushDeadline::next_fragment`).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_a_probe_begins_asks_every_fragments_room_with_no_wait() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let conf = waits(0);
        let own_wait = PushDeadline::new(false, &conf).ask();
        assert!(
            own_wait != RoomWait::Block { wait_us: 0 },
            "CONTROL: a blocking message's own wait is not none"
        );
        for (deadline, next) in [
            (PushDeadline::new(false, &conf), own_wait),
            (
                PushDeadline::probe(false, &conf),
                RoomWait::Block { wait_us: 0 },
            ),
            (
                PushDeadline::probe(true, &conf),
                RoomWait::Drop { wait_us: 0 },
            ),
        ] {
            let droppable = deadline.droppable();
            let socket = Socket::with_room(64);
            let mut place = SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), false);
            let body = body(LONG);
            assert_eq!(
                place.push_riding(
                    &socket,
                    message(true, droppable),
                    WireWriter::new(&body),
                    ALONE,
                    &mut { deadline }
                ),
                Ok(PushOutcome::Pushed)
            );
            assert!(socket.seen().len() > 2, "a chain: {}", socket.seen().len());
            let asked = socket.asked.borrow();
            assert!(
                asked.len() > 1 && asked[1..].iter().all(|ask| *ask == next),
                "each next fragment asks with {next:?} ({deadline:?}): {asked:?}"
            );
        }
    }

    /// A blocking chain of the sender named 7 whose second fragment finds no room, on a place
    /// with a 24-byte batch: kept, the first fragment alone left. What `LONG` is pushed by.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    fn keep_a_chain(place: &mut Place, socket: &Socket, conf: &TxQueueConf) {
        keep_a_chain_within(place, socket, PushDeadline::probe(false, conf).of_sender(7));
    }

    /// [`keep_a_chain`] of the sender `deadline` names.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    fn keep_a_chain_within(place: &mut Place, socket: &Socket, deadline: PushDeadline) {
        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        let long = body(LONG);
        assert_eq!(
            place.push_riding(
                socket,
                message(true, false),
                WireWriter::new(&long),
                ALONE,
                &mut { deadline }
            ),
            Ok(PushOutcome::Congested),
            "kept, the sender's to send again"
        );
        assert_eq!(socket.seen().len(), 1, "the first fragment alone");
        assert_eq!(
            place.next_sn(Priority::DEFAULT, true),
            crate::sn::from_wire(1),
            "the kept fragment's number is not taken"
        );
    }

    /// The message the kept-chain tests push: a chain of several 24-byte fragments.
    #[cfg(feature = "transport-fragmentation")]
    const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";

    /// `bytes` pushed alone within `deadline`.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    fn push_by(
        place: &mut Place,
        socket: &Socket,
        message: PlaceMessage,
        bytes: &'static [u8],
        deadline: PushDeadline,
    ) -> Result<PushOutcome, SendWireError> {
        let body = body(bytes);
        place.push_riding(socket, message, WireWriter::new(&body), ALONE, &mut {
            deadline
        })
    }

    /// A chain its sender gave up is no one's: the next message of any sender cuts it where its link
    /// has the room, and is sent. Turned red by a message still held behind the chain, or by one
    /// that is answered as sent with the chain kept.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_chain_its_sender_gave_up_gives_way_to_the_next_message() {
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        let other = |place: &mut Place| {
            push_by(
                place,
                &socket,
                message(true, false),
                b"other",
                PushDeadline::probe(true, &conf),
            )
        };
        place.give_chain(&|kept| kept == 8, super::NO_SENDER);
        assert_eq!(other(&mut place), Ok(PushOutcome::Congested), "not its own");
        place.give_chain(&|kept| kept == 7, super::NO_SENDER);
        assert!(!place.keeps_chain_for(7));
        assert_eq!(other(&mut place), Ok(PushOutcome::Pushed));
        assert!(!place.keeps_chain_for(8), "nor kept for another");
        let seen = socket.seen();
        assert!(seen.last().is_some_and(|last| last.ends_with(b"other")));
    }

    /// A chain its sender gave up goes on with its own message alone, brought back under a name of many
    /// messages: a message as long under such a name, and one under no name, cut it and are sent as
    /// their own. Given to a sender again it holds every other up, and the message goes on under that
    /// name. CONTROL: the frames of an unbroken chain. Turned red by a chain given up that is gone on
    /// with by its length alone (`PlaceState::resume_chain`), or by one given back that others cut.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_chain_given_up_goes_on_with_its_own_message_alone() {
        const OTHER: &[u8] = b"ZYXWVUTSRQPONMLKJIHGFEDCBAzyxwvutsrqponmlkjihg";
        assert_eq!(OTHER.len(), LONG.len(), "CONTROL");
        let conf = waits(0);
        let name = crate::tx_deadline::answer_sender(7);
        let named = |sender| PushDeadline::probe(false, &conf).of_sender(sender);
        let unbroken = Socket::with_room(64);
        push_by(
            &mut place(24, false),
            &unbroken,
            message(true, false),
            LONG,
            PushDeadline::new(false, &conf),
        )
        .expect("CONTROL: the unbroken chain");
        let refused = crate::tx_deadline::refused_answer(7);
        let cases = [
            (name, LONG, false),
            (name, LONG, true),
            (name, OTHER, false),
            (super::NO_SENDER, LONG, false),
            (super::NO_SENDER, OTHER, false),
        ];
        let under = [super::NO_SENDER, refused];
        for (no_one, (back, bytes, given_back)) in under
            .iter()
            .flat_map(|&no_one| cases.map(|case| (no_one, case)))
        {
            let socket = Socket::with_room(64);
            let mut place = place(24, false);
            keep_a_chain_within(&mut place, &socket, named(name));
            place.give_chain(&|kept| kept == name, no_one);
            assert!(!place.keeps_chain_of(&|kept| kept == name));
            if given_back {
                place.give_chain(&|kept| kept == no_one, name);
                assert!(place.keeps_chain_for(name));
                assert_eq!(
                    push_by(&mut place, &socket, message(true, false), OTHER, named(9)),
                    Ok(PushOutcome::Congested),
                    "held for its sender"
                );
            }
            assert_eq!(
                push_by(
                    &mut place,
                    &socket,
                    message(true, false),
                    bytes,
                    named(back)
                ),
                Ok(PushOutcome::Pushed)
            );
            let went_on = back == name && bytes == LONG;
            assert_eq!(
                socket.seen() == unbroken.seen(),
                went_on,
                "{back:#x} given back {given_back}"
            );
            let end = &bytes[bytes.len() - 4..];
            let seen = socket.seen();
            assert!(seen.last().is_some_and(|last| last.ends_with(end)));
            // The first fragment of the cut chain, its lead, and the message's own chain.
            let frames = unbroken.seen().len() + if went_on { 0 } else { 2 };
            assert_eq!(seen.len(), frames);
            #[cfg(feature = "link-loss-count")]
            assert_eq!(socket.lost.get(), 0, "its program was told");
        }
    }

    /// A chain kept of a session its program drives holds no message up, whichever channel it rides and
    /// whoever sends it: with room the message leaves behind the chain's cut, and with none the chain is
    /// kept, which the program's own message goes on with then. The CONTROL is a chain a sender that comes
    /// back for it keeps, which holds each of them up. Turned red by a chain that gives way to its own
    /// channel alone (`tx_deadline::waits_for_no_maker`), or by one cut for a message that is not sent.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_driving_programs_chain_gives_way_to_every_message_with_room() {
        use crate::tx_deadline::{of_many_messages, PROGRAM_SENDER};
        let conf = waits(0);
        let named = |sender| PushDeadline::probe(false, &conf).of_sender(sender);
        for (keeper, gives_way) in [(PROGRAM_SENDER, true), (of_many_messages(9), false)] {
            for back in [super::NO_SENDER, 7, of_many_messages(8), PROGRAM_SENDER] {
                for reliable in [true, false] {
                    let of = (keeper, back, reliable);
                    let socket = Socket::with_room(64);
                    let mut place = place(24, false);
                    keep_a_chain_within(&mut place, &socket, named(keeper));
                    let mut other = || {
                        let message = message(reliable, false);
                        push_by(&mut place, &socket, message, b"other", named(back))
                    };
                    if !gives_way {
                        assert_eq!(other(), Ok(PushOutcome::Congested), "CONTROL: {of:x?}");
                        continue;
                    }
                    socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
                    assert_eq!(other(), Ok(PushOutcome::Congested), "no room: {of:x?}");
                    assert_eq!(socket.seen().len(), 1, "nothing written: {of:x?}");
                    assert_eq!(other(), Ok(PushOutcome::Pushed), "{of:x?}");
                    assert!(!place.keeps_chain_for(keeper), "{of:x?}");
                    let seen = socket.seen();
                    assert!(seen.last().is_some_and(|last| last.ends_with(b"other")));
                }
            }
        }
    }

    /// A chain of a session its program drives that goes to its end gives way to no message, the
    /// program's own on its lane among them: its other links were sent the message on that promise. It
    /// goes on with its own alone. Turned red by a chain to its end that gives way as one the program
    /// may not come back for (`tx_deadline::waits_for_no_maker`).
    #[cfg(wz_chain_to_end)]
    #[test]
    fn a_driving_programs_chain_to_its_end_gives_way_to_none() {
        use crate::tx_deadline::PROGRAM_SENDER;
        let conf = waits(0);
        let to_its_end = || PushDeadline::to_the_end(false, &conf, false).of_sender(PROGRAM_SENDER);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain_within(&mut place, &socket, to_its_end());
        for back in [7, PROGRAM_SENDER] {
            for reliable in [true, false] {
                let named = PushDeadline::probe(false, &conf).of_sender(back);
                let other = push_by(
                    &mut place,
                    &socket,
                    message(reliable, false),
                    b"other",
                    named,
                );
                assert_eq!(other, Ok(PushOutcome::Congested), "{back:x} {reliable}");
                assert!(place.room_is_owed(), "{back:x} {reliable}");
            }
        }
        assert_eq!(socket.seen().len(), 1, "nothing written");
        let own = push_by(
            &mut place,
            &socket,
            message(true, false),
            LONG,
            to_its_end(),
        );
        assert_eq!(own, Ok(PushOutcome::Pushed));
        assert!(!place.room_is_owed());
    }

    /// An answer that comes back with another reply than the one it was refused has it sent whole, the
    /// chain of the first cut, and nothing is counted lost, as it was told of the refusal. CONTROL: the
    /// same reply goes on. Turned red by a refused reply counted as a loss (`PlaceState::resume_chain`).
    #[cfg(all(
        feature = "replay-cache",
        feature = "link-loss-count",
        feature = "tx-kept-chain",
        feature = "transport-fragmentation"
    ))]
    #[test]
    fn a_refused_reply_another_is_made_for_is_no_loss() {
        const OTHER: &[u8] = b"ZYXWVUTSRQPONMLKJIHGFEDCBAzyxwvutsrqponmlkjihg";
        let conf = waits(0);
        let name = crate::tx_deadline::answer_sender(7);
        let named = || PushDeadline::probe(false, &conf).of_sender(name);
        for bytes in [LONG, OTHER] {
            let socket = Socket::with_room(64);
            let mut place = place(24, false);
            keep_a_chain_within(&mut place, &socket, named());
            assert_eq!(
                push_by(&mut place, &socket, message(true, false), bytes, named()),
                Ok(PushOutcome::Pushed)
            );
            assert_eq!(socket.lost.get(), 0);
            let end = &bytes[bytes.len() - 4..];
            assert!(socket.seen().last().is_some_and(|last| last.ends_with(end)));
        }
    }

    /// A message its session holds back leaves no fragment and takes no number, whether its sender
    /// asked once or spent its wait, and is its sender's to send again as one its link has no room
    /// for; one that fits the frame goes, and a chain begun before the hold goes to its end. The
    /// CONTROL is the same message once let go. Turned red by a chain begun under the hold, a number
    /// left out for it, or a kept chain that stops there.
    #[cfg(wz_chain_hold)]
    #[test]
    fn a_chain_held_back_leaves_nothing_and_takes_no_number() {
        let conf = waits(0);
        let asks = || PushDeadline::probe(false, &conf).of_sender(7);
        let socket = Socket::with_room(64);
        let mut held = place(24, false);
        for deadline in [asks(), PushDeadline::spent(false, &conf).of_sender(7)] {
            assert_eq!(
                push_by(
                    &mut held,
                    &socket,
                    message(true, false),
                    LONG,
                    deadline.holding_chain()
                ),
                Ok(PushOutcome::Congested)
            );
        }
        assert!(socket.seen().is_empty(), "nothing left");
        assert_eq!(
            held.next_sn(Priority::DEFAULT, true),
            crate::sn::from_wire(0),
            "no number is left out"
        );
        assert_eq!(
            push_by(
                &mut held,
                &socket,
                message(true, false),
                b"other",
                asks().holding_chain()
            ),
            Ok(PushOutcome::Pushed),
            "one frame goes"
        );
        assert_eq!(socket.seen().len(), 1);
        assert_eq!(
            push_by(&mut held, &socket, message(true, false), LONG, asks()),
            Ok(PushOutcome::Pushed),
            "CONTROL: let go"
        );
        assert!(socket.seen().len() > 3, "a chain of three or more");

        let socket = Socket::with_room(64);
        let mut begun = place(24, false);
        keep_a_chain(&mut begun, &socket, &conf);
        assert_eq!(
            push_by(
                &mut begun,
                &socket,
                message(true, false),
                LONG,
                asks().holding_chain()
            ),
            Ok(PushOutcome::Pushed),
            "begun before the hold"
        );
        assert!(socket.seen().len() > 2, "to its end");
    }

    /// The last number of a lane is not told between the fragments of a chain kept there, whose peer would let go of those it has at a number it had,
    /// and again once the chain is done. Turned red by a number told while a chain is kept
    /// (`SendPlace::last_left`).
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "transport-keepalive"
    ))]
    #[test]
    fn a_lanes_last_number_is_not_told_between_the_fragments_of_a_chain() {
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        let told = |place: &Place| place.last_left(place.numbers().ring(), Priority::DEFAULT, true);
        let before = told(&place).expect("nothing waits");
        assert_eq!(
            crate::sn::increment(place.numbers().ring(), before),
            place.next_sn(Priority::DEFAULT, true),
            "CONTROL: the number before the first"
        );
        keep_a_chain(&mut place, &socket, &conf);
        assert_eq!(told(&place), None, "the rest of the chain waits");
        let rest = PushDeadline::probe(false, &conf).of_sender(7);
        assert_eq!(
            push_by(&mut place, &socket, message(true, false), LONG, rest),
            Ok(PushOutcome::Pushed)
        );
        let last = told(&place).expect("the chain is done");
        assert_eq!(
            crate::sn::increment(place.numbers().ring(), last),
            place.next_sn(Priority::DEFAULT, true),
            "its last fragment's"
        );
    }

    /// The last number of a lane told ahead of a datagram the socket refused, which waits in its
    /// place, is the one before that datagram's: its peer has it, and takes the datagram's as it
    /// comes. Turned red by a number taken as the frame is written.
    #[test]
    #[cfg(all(wz_place_keeps, feature = "transport-keepalive"))]
    fn a_lanes_last_number_told_ahead_of_a_kept_datagram_is_the_one_before_it() {
        let socket = Socket::with_room(0);
        let mut place = place(64, true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert!(place.holds(), "CONTROL: it waits");
        let told = |place: &Place| place.last_left(place.numbers().ring(), Priority::DEFAULT, true);
        let before = told(&place).expect("no chain waits");
        assert_eq!(
            crate::sn::increment(place.numbers().ring(), before),
            crate::sn::from_wire(0),
            "the kept datagram's number is the one behind it"
        );
        socket.room.set(1);
        assert!(!place.offer_held(&socket), "CONTROL: it left");
        assert_eq!(told(&place), Some(crate::sn::from_wire(0)));
    }

    /// A probe the socket has no room for, on a place that keeps nothing, leaves no trace: its frame
    /// takes no number, and the chain of a sender that names itself is kept from the fragment
    /// given up, so what its sender offers again is what an unbroken send leaves. Nor does the frame
    /// of a message that may not wait. Turned red by a number taken for a frame given up
    /// (`PlaceState::settle`), or by a chain cut there whose sender comes back
    /// (`PlaceState::chain`).
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_probe_the_socket_has_no_room_for_leaves_whole_when_it_is_offered_again() {
        let conf = waits(0);
        for (bytes, room) in [(&b"a"[..], 0), (LONG, 0), (LONG, 1), (LONG, 2)] {
            let probe = || PushDeadline::probe(false, &conf).of_sender(7);
            let unbroken = Socket::with_room(64);
            let mut reference = place(24, false);
            assert_eq!(
                push_by(
                    &mut reference,
                    &unbroken,
                    message(true, false),
                    bytes,
                    probe()
                ),
                Ok(PushOutcome::Pushed),
                "CONTROL"
            );
            let socket = Socket::with_room(room);
            let mut place = place(24, false);
            for _ in 0..2 {
                assert_eq!(
                    push_by(&mut place, &socket, message(true, false), bytes, probe()),
                    Ok(PushOutcome::Congested)
                );
                assert_eq!(socket.seen().len(), room);
                assert_eq!(
                    place.next_sn(Priority::DEFAULT, true),
                    crate::sn::from_wire(room as u64),
                    "nothing the socket refused is numbered"
                );
            }
            socket.room.set(64);
            assert_eq!(
                push_by(&mut place, &socket, message(true, false), bytes, probe()),
                Ok(PushOutcome::Pushed)
            );
            assert_eq!(socket.seen(), unbroken.seen(), "room for {room}");
        }
        let socket = Socket::with_room(0);
        let mut place = place(24, false);
        let spent = PushDeadline::spent(true, &conf);
        assert_eq!(
            push_by(&mut place, &socket, message(true, true), b"a", spent),
            Ok(PushOutcome::Congested),
            "given up"
        );
        assert_eq!(
            place.next_sn(Priority::DEFAULT, true),
            crate::sn::from_wire(0),
            "and numbered as the probe's was"
        );
    }

    /// A blocking chain whose fragment past its first finds no room is kept for the sender that
    /// named itself: nothing else is written on the place meanwhile, another sender, named or
    /// not, being answered congested, and once its sender comes back the chain goes on from the
    /// fragment that found no room, byte for byte the chain an unbroken send leaves. The CONTROL
    /// is the same chain of a sender that names none, cut there and left to its caller. Turned
    /// red by a chain cut while its sender may come back, a kept chain another sender writes
    /// behind, or a return that begins the chain again or skips a number.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_kept_chain_goes_on_when_its_sender_comes_back() {
        let conf = waits(0);
        let unbroken = Socket::with_room(64);
        let mut reference = place(24, false);
        assert_eq!(
            push_by(
                &mut reference,
                &unbroken,
                message(true, false),
                LONG,
                PushDeadline::new(false, &conf)
            ),
            Ok(PushOutcome::Pushed),
            "CONTROL: the unbroken chain"
        );
        assert!(unbroken.seen().len() > 2, "a chain of three or more");

        let control = Socket::with_room(64);
        let mut cut = place(24, false);
        control
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        assert_eq!(
            push_by(
                &mut cut,
                &control,
                message(true, false),
                LONG,
                PushDeadline::probe(false, &conf)
            ),
            Ok(PushOutcome::Congested),
            "CONTROL: a sender that names none has its chain cut"
        );

        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        for deadline in [
            PushDeadline::probe(false, &conf).of_sender(8),
            PushDeadline::probe(false, &conf),
            PushDeadline::probe(true, &conf).of_sender(8),
            PushDeadline::new(false, &conf),
            PushDeadline::spent(true, &conf).of_sender(8),
        ] {
            assert_eq!(
                push_by(
                    &mut place,
                    &socket,
                    message(true, false),
                    b"other",
                    deadline
                ),
                Ok(PushOutcome::Congested),
                "another sender behind the kept chain: {deadline:?}"
            );
        }
        assert_eq!(
            socket.seen().len(),
            1,
            "nothing written behind the kept chain"
        );
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                PushDeadline::probe(false, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Pushed),
            "its sender goes on with it"
        );
        assert_eq!(
            socket.seen(),
            unbroken.seen(),
            "the chain an unbroken send leaves"
        );
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                b"next",
                PushDeadline::probe(false, &conf).of_sender(8)
            ),
            Ok(PushOutcome::Pushed),
            "the place is free once the chain is done"
        );
    }

    /// The socket of [`Socket`] reached through a wire whose every send ends in the call that
    /// makes it.
    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "tx-kept-chain", not(wz_place_keeps))
    ))]
    struct EndsInCall<'s> {
        socket: &'s Socket,
        /// What each ask for a frame's room waited, of what it may.
        waited_us: u64,
    }

    #[cfg(all(
        feature = "transport-fragmentation",
        any(feature = "tx-kept-chain", not(wz_place_keeps))
    ))]
    impl PlaceWire for EndsInCall<'_> {
        const KEEPS_CHAINS: bool = false;

        fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
            self.socket.offer(datagram, priority, reliable)
        }

        fn wait_room(&self, wait_us: u64) -> Waited {
            self.socket.wait_room(wait_us)
        }

        fn ended(&self) -> bool {
            self.socket.ended()
        }

        fn frame_room(&self, priority: Priority, reliable: bool, wait: RoomWait) -> RoomAnswer {
            RoomAnswer {
                waited_us: self.waited_us.min(wait.wait_us()),
                ..self.socket.frame_room(priority, reliable, wait)
            }
        }
    }

    /// Each fragment of a chain that may not be dropped asks its link for room within the message's
    /// whole wait on a wire whose sends end in their call, as each write of zenoh-pico's chain has
    /// its socket's whole timeout, and the fragments of one that may be dropped within what is left
    /// of one wait. The CONTROL is the same chain on a wire whose senders come back, where a fragment
    /// sent extends the wait of the next. Turned red by a chain that extends its deadline whatever
    /// its wire's `PlaceWire::KEEPS_CHAINS`, by a droppable one whose every fragment has the whole
    /// wait, or by one that spends a blocking message's.
    #[cfg(all(feature = "transport-fragmentation", not(wz_place_keeps)))]
    #[test]
    fn the_fragments_of_a_droppable_send_that_ends_in_its_call_share_its_one_wait() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let conf = TxQueueConf {
            max_wait_before_drop_fragments_us: 1_000_000,
            ..waits(1_000)
        };
        let asked = |in_call: bool, droppable: bool| {
            let socket = Socket::with_room(64);
            let mut place = place(24, false);
            let (body, deadline) = (body(LONG), PushDeadline::new(droppable, &conf));
            let body = WireWriter::new(&body);
            let sent = if in_call {
                let wire = EndsInCall {
                    socket: &socket,
                    waited_us: 400,
                };
                place.push_riding(&wire, message(true, droppable), body, ALONE, &mut {
                    deadline
                })
            } else {
                place.push_riding(&socket, message(true, true), body, ALONE, &mut { deadline })
            };
            assert_eq!(sent, Ok(PushOutcome::Pushed));
            let asked = socket.asked.borrow().clone();
            asked
        };
        let whole = RoomWait::Drop { wait_us: 1_000 };
        let comes_back = asked(false, true);
        assert!(comes_back.len() > 2, "CONTROL: the message is a chain");
        assert_eq!(comes_back[0], whole, "CONTROL: the message's wait");
        assert!(
            comes_back[1..].iter().all(|wait| *wait != whole),
            "CONTROL: each fragment sent extends the wait"
        );
        let left = (0..comes_back.len() as u64).map(|sent| RoomWait::Drop {
            wait_us: 1_000u64.saturating_sub(400 * sent),
        });
        assert_eq!(asked(true, true), left.collect::<Vec<_>>());
        let blocks = asked(true, false);
        assert_eq!(blocks.len(), comes_back.len(), "CONTROL: the same chain");
        assert_eq!(blocks[0], PushDeadline::new(false, &conf).ask());
        assert!(blocks.iter().all(|wait| *wait == blocks[0]));
    }

    /// A chain cut for want of room is kept for no one on a wire whose sends end in their call,
    /// whoever its sender says it is: the next message of another sender is written behind it. The
    /// CONTROL is the same chain on a wire whose senders come back, which refuses that message.
    /// Turned red by a push that keeps a chain, or resumes one, whatever its wire's
    /// `PlaceWire::KEEPS_CHAINS`.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_wire_whose_sends_end_in_their_call_keeps_no_chain() {
        let conf = waits(0);
        let other = PushDeadline::probe(false, &conf).of_sender(8);
        let comes_back = Socket::with_room(64);
        let mut control = place(24, false);
        keep_a_chain(&mut control, &comes_back, &conf);
        assert_eq!(
            push_by(
                &mut control,
                &comes_back,
                message(true, false),
                b"next",
                other
            ),
            Ok(PushOutcome::Congested),
            "CONTROL: refused behind the kept chain"
        );

        let socket = Socket::with_room(64);
        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        let wire = EndsInCall {
            socket: &socket,
            waited_us: 0,
        };
        let mut place = place(24, false);
        // A send that ends in its call is made by no sender that comes back.
        let mut send = |bytes: &'static [u8]| {
            let deadline = PushDeadline::new(false, &conf).of_sender(7);
            let body = body(bytes);
            place.push_riding(
                &wire,
                message(true, false),
                WireWriter::new(&body),
                ALONE,
                &mut { deadline },
            )
        };
        assert_eq!(
            send(LONG),
            Ok(PushOutcome::ChainExpired),
            "the chain found no room"
        );
        assert_eq!(send(b"next"), Ok(PushOutcome::Pushed), "none is kept");
    }

    /// A kept chain whose sender comes back past its wait and finds no room is cut there, the
    /// message's expiry, with the stop fragment one number past the fragment that found none;
    /// the place is free behind it. Turned red by a spent return that keeps the chain again, or
    /// a cut that leaves the chain kept.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "tx-fragment-credit"
    ))]
    #[test]
    fn a_kept_chain_whose_sender_spent_its_wait_is_cut_at_its_expiry() {
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                PushDeadline::spent(false, &conf).of_sender(7)
            ),
            Ok(PushOutcome::ChainExpired)
        );
        let stop = crate::frame_encode::build_fragment_drop_wire(2, true, None);
        let seen = socket.seen();
        assert_eq!(seen.len(), 2, "the first fragment, then the stop");
        assert_eq!(seen[1], stop, "the stop past the cut fragment's number");
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                b"next",
                PushDeadline::probe(false, &conf).of_sender(8)
            ),
            Ok(PushOutcome::Pushed),
            "nothing kept behind the cut"
        );
        assert_eq!(socket.seen()[2], frame(true, 3, &[b"next"]));
    }

    /// A blocking sender of another name that spent its whole wait behind a kept chain waited
    /// longer than the chain's sender may: the chain is cut, and that sender's message leaves at
    /// the number its next fragment would have had. The chain's sender coming back then finds nothing kept and sends its message as a chain of its own. Turned red by
    /// a kept chain that holds the place past every other sender's wait, or one a sender of
    /// another name goes on with.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_kept_chain_is_cut_by_a_blocking_sender_that_waited_it_out() {
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                b"other",
                PushDeadline::spent(false, &conf).of_sender(8)
            ),
            Ok(PushOutcome::Pushed)
        );
        let seen = socket.seen();
        assert_eq!(seen.len(), 2, "the first fragment, the message");
        assert_eq!(
            seen[1],
            frame(true, 1, &[b"other"]),
            "the message at the number after the cut"
        );
        let before = seen.len();
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                PushDeadline::probe(false, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Pushed),
            "its sender sends the message again whole"
        );
        let unbroken = Socket::with_room(64);
        let mut reference = self::place(24, false);
        push_by(
            &mut reference,
            &unbroken,
            message(true, false),
            LONG,
            PushDeadline::new(false, &conf),
        )
        .expect("CONTROL: the unbroken chain");
        // The cut left no stop, so its end goes ahead of the chain.
        assert_eq!(
            socket.seen().len() - before,
            unbroken.seen().len() + 1,
            "a whole chain of its own"
        );
    }

    /// A message that cuts a kept chain has the one room its link had: it leaves next, at the number
    /// the chain's next fragment would have had, and the peer is told of the chain's end behind it,
    /// once there is room again. Turned red by a cut that sends the chain's stop in that room
    /// (`PlaceState::resume_chain`), behind which the message finds none.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_message_that_cuts_a_kept_chain_has_the_room_its_link_had() {
        let conf = waits(0);
        // The chain's first fragment, and one datagram more.
        let socket = Socket::with_room(2);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                b"other",
                PushDeadline::spent(false, &conf).of_sender(8)
            ),
            Ok(PushOutcome::Pushed)
        );
        assert_eq!(socket.seen()[1], frame(true, 1, &[b"other"]));
        #[cfg(wz_tells_cut)]
        {
            assert!(place.tell_cut_end(&socket, Priority::DEFAULT), "no room");
            socket.room.set(1);
            assert!(!place.tell_cut_end(&socket, Priority::DEFAULT), "told");
            assert_eq!(
                empty_firsts(&socket.seen()),
                [3],
                "past the number left out"
            );
        }
    }

    /// A sender that holds the room it sends in, behind a chain kept for another, is not refused
    /// the room it was promised: the kept chain gives way, and the message leaves after it; the
    /// chain's sender, back, finds nothing kept and sends its message whole again. The CONTROL is the same message by a sender that holds
    /// no room, answered congested. Turned red by a reserved send answered congested behind a kept
    /// chain (`resume_chain`'s `reserved`).
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_kept_chain_gives_way_to_a_sender_that_holds_its_room() {
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        let other = body(b"other");
        assert_eq!(
            place.push_riding(
                &socket,
                message(true, false),
                WireWriter::new(&other),
                ALONE,
                &mut PushDeadline::new(false, &conf)
            ),
            Ok(PushOutcome::Congested),
            "CONTROL: a sender that holds no room"
        );
        let reserved = PlaceRide {
            in_window: false,
            reserved: true,
        };
        assert_eq!(
            place.push_riding(
                &socket,
                message(true, false),
                WireWriter::new(&other),
                reserved,
                &mut PushDeadline::new(false, &conf)
            ),
            Ok(PushOutcome::Pushed),
            "the promised room is not refused"
        );
        let seen = socket.seen();
        assert_eq!(seen.len(), 2, "the first fragment, the message");
        assert_eq!(
            seen[1],
            frame(true, 1, &[b"other"]),
            "the message at the number after the cut"
        );
        let before = seen.len();
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                PushDeadline::probe(false, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Pushed),
            "the chain's sender sends its message whole again"
        );
        assert!(
            socket.seen().len() - before > 2,
            "a whole chain of its own: {}",
            socket.seen().len() - before
        );
    }

    /// A chain that goes to its end gives way to no other sender, neither one that spent its wait
    /// nor one that holds room it was promised, and its place owes it the link's next room until
    /// its sender, back, brings it to its end in the frames an unbroken send leaves. CONTROL: a
    /// chain that does not go to its end is owed no room, so another sender may be promised it.
    /// Turned red by a chain cut for either of them (`PlaceState::resume_chain`), or by room
    /// promised behind one kept (`SendPlace::room_is_owed`).
    #[cfg(wz_chain_to_end)]
    #[test]
    fn a_chain_that_goes_to_its_end_gives_way_to_no_sender() {
        let conf = waits(0);
        let unbroken = Socket::with_room(64);
        let mut reference = place(24, false);
        assert_eq!(
            push_by(
                &mut reference,
                &unbroken,
                message(true, false),
                LONG,
                PushDeadline::new(false, &conf)
            ),
            Ok(PushOutcome::Pushed),
            "CONTROL: the unbroken chain"
        );
        let mut control = place(24, false);
        keep_a_chain(&mut control, &Socket::with_room(64), &conf);
        assert!(
            !control.room_is_owed() && !control.keeps_chain_to_end(),
            "CONTROL: a chain a sender may cut"
        );

        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        assert!(!place.room_is_owed(), "nothing kept");
        let to_the_end = PushDeadline::to_the_end(false, &conf, false).of_sender(7);
        keep_a_chain_within(&mut place, &socket, to_the_end);
        assert!(place.room_is_owed() && place.keeps_chain_to_end());
        let other = body(b"other");
        let reserved = PlaceRide {
            in_window: false,
            reserved: true,
        };
        for (ride, deadline) in [
            (ALONE, PushDeadline::spent(false, &conf).of_sender(8)),
            (reserved, PushDeadline::new(false, &conf)),
        ] {
            assert_eq!(
                place.push_riding(
                    &socket,
                    message(true, false),
                    WireWriter::new(&other),
                    ride,
                    &mut { deadline }
                ),
                Ok(PushOutcome::Congested),
                "another sender behind the chain: {deadline:?}"
            );
        }
        assert_eq!(socket.seen().len(), 1, "nothing written behind the chain");
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                PushDeadline::to_the_end(false, &conf, false).of_sender(7)
            ),
            Ok(PushOutcome::Pushed),
            "the sender back with room"
        );
        assert!(
            !place.room_is_owed() && !place.keeps_chain_to_end(),
            "nothing kept past its end"
        );
        assert_eq!(socket.seen(), unbroken.seen());
    }

    /// A droppable chain whose fragment past its first finds no room is kept for its sender as a
    /// blocking one is, the place telling how many of its fragments left (one: the first), and
    /// goes on from the fragment that found no room once its sender comes back with room, byte
    /// for byte the chain an unbroken send leaves. Back with its wait spent and still no room,
    /// the sender has it cut there, a drop and not an expiry, with the stop fragment at the cut
    /// fragment's number where the build carries one, and the place is free behind it. The
    /// CONTROL is the same chain of a droppable sender that names none, cut at once. Red if
    /// `PushDeadline::keeps_chain` cuts a droppable chain its sender comes back for, if
    /// `FragmentPlan::yielded` miscounts, or if a spent droppable return reads as an expiry.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_droppable_chain_is_kept_for_its_sender_until_its_wait_is_spent() {
        let conf = waits(0);
        let control = Socket::with_room(64);
        let mut cut = place(24, false);
        control
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        assert_eq!(
            push_by(
                &mut cut,
                &control,
                message(true, true),
                LONG,
                PushDeadline::probe(true, &conf)
            ),
            Ok(PushOutcome::Congested),
            "CONTROL: a droppable sender that names none has its chain cut"
        );
        assert_eq!(cut.kept_chain_sent(0), None, "CONTROL: nothing kept");

        let unbroken = Socket::with_room(64);
        let mut reference = place(24, false);
        push_by(
            &mut reference,
            &unbroken,
            message(true, true),
            LONG,
            PushDeadline::new(true, &conf),
        )
        .expect("CONTROL: the unbroken chain");

        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested]);
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, true),
                LONG,
                PushDeadline::probe(true, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Congested),
            "kept, the sender's to send again"
        );
        assert_eq!(place.kept_chain_sent(7), Some(1), "the first fragment left");
        assert_eq!(place.kept_chain_sent(8), None, "kept for its sender alone");
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, true),
                LONG,
                PushDeadline::probe(true, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Pushed),
            "its sender goes on with it once there is room"
        );
        assert_eq!(
            socket.seen(),
            unbroken.seen(),
            "the chain an unbroken send leaves"
        );

        let spent = Socket::with_room(64);
        let mut dropped = self::place(24, false);
        spent
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Congested, LinkRoom::Congested]);
        assert_eq!(
            push_by(
                &mut dropped,
                &spent,
                message(true, true),
                LONG,
                PushDeadline::probe(true, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Congested)
        );
        assert_eq!(
            push_by(
                &mut dropped,
                &spent,
                message(true, true),
                LONG,
                PushDeadline::spent(true, &conf).of_sender(7)
            ),
            Ok(PushOutcome::Congested),
            "a drop at the spent wait, not an expiry"
        );
        assert_eq!(
            dropped.kept_chain_sent(7),
            None,
            "nothing kept past the cut"
        );
        let stop = usize::from(cfg!(feature = "tx-fragment-credit"));
        assert_eq!(
            spent.seen().len(),
            1 + stop,
            "the first fragment, then the stop where the build sends one"
        );
        assert_eq!(
            push_by(
                &mut dropped,
                &spent,
                message(true, false),
                b"next",
                PushDeadline::probe(false, &conf).of_sender(8)
            ),
            Ok(PushOutcome::Pushed),
            "the place is free behind the cut"
        );
    }

    /// A place that loses its batch lets go of the chain it kept, so the next sender is not
    /// answered congested behind it. Turned red by `lose_batch` that leaves the chain kept.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_place_that_loses_its_batch_lets_go_of_a_kept_chain() {
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain(&mut place, &socket, &conf);
        place.lose_batch();
        assert_eq!(
            push_by(
                &mut place,
                &socket,
                message(true, false),
                b"next",
                PushDeadline::probe(false, &conf).of_sender(8)
            ),
            Ok(PushOutcome::Pushed)
        );
    }

    /// A sender that waits for its link's room comes back with its message at every look at the
    /// link, and none of them reads the message again to tell it: over one wait the bytes read for
    /// that are no more than the message holds, however many looks found no room, and the chain
    /// goes on to its end then. Turned red by a message digested as it is kept and as its sender
    /// comes back, at every look.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_wait_for_room_reads_its_message_no_more_than_once() {
        const LOOKS: usize = 50;
        let conf = waits(0);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        super::DIGESTED.set(0);
        keep_a_chain(&mut place, &socket, &conf);
        let back = || PushDeadline::probe(false, &conf).of_sender(7);
        for look in 0..LOOKS {
            socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
            assert_eq!(
                push_by(&mut place, &socket, message(true, false), LONG, back()),
                Ok(PushOutcome::Congested),
                "look {look} finds no room"
            );
        }
        assert_eq!(socket.seen().len(), 1, "CONTROL: no look wrote a fragment");
        assert_eq!(
            push_by(&mut place, &socket, message(true, false), LONG, back()),
            Ok(PushOutcome::Pushed),
            "the chain goes on once there is room"
        );
        let read = super::DIGESTED.get();
        assert!(
            read <= LONG.len(),
            "{read} bytes read to tell a message of {} over {LOOKS} looks",
            LONG.len()
        );
    }

    /// A message's digest is that of the bytes it writes, however the encoder hands them over
    /// (several pieces, single bytes), so the same message digests the same on each pass; other
    /// bytes, here one byte changed, digest otherwise, and a body that refuses its message
    /// digests as zero. Turned red by a lending build's digest that drops the bytes of one way of
    /// writing them, or one taken over the bytes' count alone.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_message_is_digested_by_the_bytes_it_writes() {
        use super::{digest_on, message_digest, DIGEST_START};

        let pieces = |out: &mut Layout<'_>| -> Result<(), CodecError> {
            out.bytes(b"0123");
            out.byte(b'4');
            out.bytes(b"56789");
            Ok(())
        };
        let whole = body(b"0123456789");
        let other = body(b"0123456780");
        let refused =
            |_: &mut Layout<'_>| -> Result<(), CodecError> { Err(CodecError::BufferOverflow) };
        let want = digest_on(DIGEST_START, b"0123456789");
        assert_eq!(message_digest(WireWriter::new(&whole)), want);
        assert_eq!(message_digest(WireWriter::new(&pieces)), want);
        assert_ne!(message_digest(WireWriter::new(&other)), want);
        assert_eq!(message_digest(WireWriter::new(&refused)), 0);
    }

    /// The sender of a kept chain that comes back with another message does not finish the kept
    /// chain with its bytes: the kept chain is cut, and the message leaves as a chain of its own,
    /// begun behind the number the cut left out, as many fragments as it makes alone. Another message is one of the same length under a name
    /// of many messages, told by its bytes; one of another length under the name of one message; and
    /// that sender's own, of the same length, behind a chain kept of a message sent ahead of it.
    /// Turned red by a return that asks no digest under a name of many (`PlaceState::digest`), or no
    /// length, or that reads the two names as one message's (`PlaceState::resume_chain`).
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_kept_chains_sender_back_with_another_message_sends_it_as_its_own_chain() {
        const OTHER: &[u8] = b"ZYXWVUTSRQPONMLKJIHGFEDCBAzyxwvutsrqponmlkjihg";
        const LONGER: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJK";
        assert_eq!(
            (OTHER.len(), LONGER.len()),
            (LONG.len(), LONG.len() + 1),
            "CONTROL: a message of the same length, and one a byte longer"
        );
        let many = crate::tx_deadline::of_many_messages(7);
        for (kept, back, other) in [(many, many, OTHER), (7, 7, LONGER), (many, 7, OTHER)] {
            let conf = waits(0);
            let socket = Socket::with_room(64);
            let mut place = place(24, false);
            let named = |sender| PushDeadline::probe(false, &conf).of_sender(sender);
            keep_a_chain_within(&mut place, &socket, named(kept));
            assert!(
                place.keeps_chain_for(back),
                "the chain is the sender's whatever its name says ({kept:#x}, {back:#x})"
            );
            assert_eq!(
                push_by(
                    &mut place,
                    &socket,
                    message(true, false),
                    other,
                    named(back)
                ),
                Ok(PushOutcome::Pushed)
            );
            let unbroken = Socket::with_room(64);
            let mut reference = self::place(24, false);
            push_by(
                &mut reference,
                &unbroken,
                message(true, false),
                other,
                PushDeadline::new(false, &conf),
            )
            .expect("CONTROL: the message's own chain");
            let seen = socket.seen();
            // The First that carries nothing leads the chain.
            assert_eq!(seen.len(), 2 + unbroken.seen().len());
            assert_eq!(
                (seen[1][1], seen[2][1]),
                (2, 3),
                "begun behind the number the cut left out"
            );
            assert!(
                seen.last()
                    .is_some_and(|last| last.ends_with(&other[other.len() - 4..])),
                "the other message's bytes end it"
            );
        }
    }

    /// A sender of many messages has the message it comes back with read once for each time it
    /// comes back, beside the once its chain was kept, and its chain goes on with the message it
    /// was cut from. The CONTROL is a name of one message, read not at all. Turned red by a digest
    /// taken again as the chain is kept again, or by one taken for a name of one message.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_name_of_many_messages_has_each_return_read_once() {
        let conf = waits(0);
        for (sender, reads) in [(crate::tx_deadline::of_many_messages(7), 1), (7, 0)] {
            let named = || PushDeadline::probe(false, &conf).of_sender(sender);
            let socket = Socket::with_room(64);
            let mut place = place(24, false);
            super::DIGESTED.set(0);
            keep_a_chain_within(&mut place, &socket, named());
            assert_eq!(super::DIGESTED.take(), reads * LONG.len(), "as it is kept");
            socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
            for want in [PushOutcome::Congested, PushOutcome::Pushed] {
                assert_eq!(
                    push_by(&mut place, &socket, message(true, false), LONG, named()),
                    Ok(want)
                );
                assert_eq!(super::DIGESTED.take(), reads * LONG.len(), "{want:?}");
            }
        }
    }

    /// The sender of a kept chain back with another message its link has no room for either, as a
    /// program that makes several puts between two steps of its session is, is refused with the
    /// chain still kept and nothing written; back with the cut message once the link has room, it
    /// goes on from the fragment that found none, and the other message follows. The wire is what
    /// two unbroken sends leave, and a reader that joins a channel's fragments until one says no
    /// more follow, reading no marker, takes each message whole and once. CONTROL: the other
    /// message with room lets the chain go
    /// (`a_kept_chains_sender_back_with_another_message_sends_it_as_its_own_chain`). Turned red by
    /// a chain let go of for a message that is not sent (`resume_chain`): its fragments on the
    /// wire are followed by the chain made again from its first, which such a reader joins to them.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    #[test]
    fn a_kept_chain_stays_behind_another_message_of_its_sender_with_no_room() {
        const OTHER: &[u8] = b"ZYXWVUTSRQPONMLKJIHGFEDCBAzyxwvutsrqponmlkjihg";
        let conf = waits(0);
        let many = crate::tx_deadline::of_many_messages(7);
        let program = || PushDeadline::probe(false, &conf).of_sender(many);
        let socket = Socket::with_room(64);
        let mut place = place(24, false);
        keep_a_chain_within(&mut place, &socket, program());
        socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
        assert_eq!(
            push_by(&mut place, &socket, message(true, false), OTHER, program()),
            Ok(PushOutcome::Congested),
            "the other message is refused for want of room"
        );
        assert!(
            place.keeps_chain_for(7),
            "the chain is still kept for its sender"
        );
        assert_eq!(
            socket.seen().len(),
            1,
            "nothing written behind the kept chain"
        );
        assert_eq!(
            push_by(&mut place, &socket, message(true, false), LONG, program()),
            Ok(PushOutcome::Pushed),
            "its sender goes on with it"
        );
        assert_eq!(
            push_by(&mut place, &socket, message(true, false), OTHER, program()),
            Ok(PushOutcome::Pushed),
            "the other message after it"
        );

        let unbroken = Socket::with_room(64);
        let mut reference = self::place(24, false);
        for bytes in [LONG, OTHER] {
            assert_eq!(
                push_by(
                    &mut reference,
                    &unbroken,
                    message(true, false),
                    bytes,
                    PushDeadline::new(false, &conf)
                ),
                Ok(PushOutcome::Pushed),
                "CONTROL: an unbroken send"
            );
        }
        assert_eq!(
            socket.seen(),
            unbroken.seen(),
            "the wire two unbroken sends leave"
        );
        assert_eq!(
            joined_without_markers(&socket.seen()),
            [LONG.to_vec(), OTHER.to_vec()]
        );
    }

    /// The messages a reader that reads no marker of a fragment takes from `datagrams`, frames and
    /// fragments numbered in one byte whose extensions are markers alone: a frame's body as one
    /// message, and a channel's fragments joined until one says no more follow, as a peer that
    /// knows no chain's start joins them.
    #[cfg(all(feature = "tx-kept-chain", feature = "transport-fragmentation"))]
    fn joined_without_markers(datagrams: &[Vec<u8>]) -> Vec<Vec<u8>> {
        use crate::ext_header::{EXT_ENC_MASK, EXT_ENC_UNIT, EXT_FLAG_Z};
        use crate::wire_const::{FLAG_T_FRAGMENT_M, FLAG_T_FRAGMENT_R, FLAG_T_Z};

        let mut staged: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
        let mut messages = Vec::new();
        for datagram in datagrams {
            let header = datagram[0];
            // Past the header and its number.
            let mut at = 2;
            if header & FLAG_T_Z != 0 {
                loop {
                    let ext = datagram[at];
                    at += 1;
                    assert_eq!(ext & EXT_ENC_MASK, EXT_ENC_UNIT, "a marker: {datagram:?}");
                    if ext & EXT_FLAG_Z == 0 {
                        break;
                    }
                }
            }
            let body = &datagram[at..];
            if header & 0x1f == T_MID_FRAGMENT {
                let chain = &mut staged[usize::from(header & FLAG_T_FRAGMENT_R != 0)];
                chain.extend_from_slice(body);
                if header & FLAG_T_FRAGMENT_M == 0 {
                    messages.push(core::mem::take(chain));
                }
            } else {
                assert_eq!(header & 0x1f, T_MID_FRAME, "a frame: {datagram:?}");
                messages.push(body.to_vec());
            }
        }
        messages
    }

    /// Without fragmentation a message past the whole batch is refused, nothing of it leaves and
    /// it takes no number. Turned red by a frame cut short or a number spent on it.
    #[cfg(not(feature = "transport-fragmentation"))]
    #[test]
    fn without_fragmentation_a_message_past_the_batch_is_refused() {
        let socket = Socket::with_room(16);
        let mut place = place(8, false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"0123456789"),
            PushOutcome::Refused(CodecError::BufferOverflow)
        );
        assert!(socket.seen().is_empty());
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0);
    }

    /// The records a ring's reader takes, each a batch, in the order they were committed.
    fn drain(ring: &TxRing<'_, Cell<bool>>) -> Vec<Vec<u8>> {
        let mut records = Vec::new();
        while ring
            .take_record_part(|batch| {
                records.push(batch.to_vec());
                batch.len()
            })
            .expect("the ring holds its records")
            > 0
        {}
        records
    }

    /// A push the ring has no room for is answered before its frame is numbered, and the batch
    /// that holds the pushed message before it stays in the ring until its reader takes it; the
    /// push after that is numbered where the refused one would have been. Turned red by a number
    /// minted before the reservation, or a committed batch given back to make room.
    #[test]
    fn a_push_the_ring_has_no_room_for_is_answered_before_it_is_numbered() {
        let socket = Socket::with_room(8);
        let mut bytes = [0u8; 24];
        let ring = TxRing::<Cell<bool>>::over(&mut bytes);
        let mut place = SendPlace::new(RingBatch::over(&ring), limits(24), false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 1);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Congested,
            "the ring holds one batch, not yet taken"
        );
        assert_eq!(
            place.next_sn(Priority::DEFAULT, true),
            1,
            "nothing numbered"
        );
        assert!(!ring.holds_reservation(), "the refused claim holds nothing");
        assert_eq!(drain(&ring), [frame(true, 0, &[b"a"])]);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Pushed
        );
        assert_eq!(drain(&ring), [frame(true, 1, &[b"b"])]);
        assert!(
            socket.seen().is_empty(),
            "nothing goes by the wire's own offer"
        );
    }

    /// A batch offered past the bytes its claim reserved is refused whole and lost, as a send the
    /// stack failed, and the ring holds nothing of it. Turned red by an offer that answers it
    /// sent, cut to the claim.
    #[test]
    fn a_batch_past_its_claim_fails_and_the_ring_holds_nothing_of_it() {
        let socket = Socket::with_room(8);
        let mut bytes = [0u8; 24];
        let ring = TxRing::<Cell<bool>>::over(&mut bytes);
        let mut batch = RingBatch::over(&ring);
        let what = BatchFor {
            priority: Priority::DEFAULT,
            reliable: true,
            kind: BatchKind::Frame,
            #[cfg(feature = "room-promises")]
            promised: false,
        };
        assert!(BatchLend::claim(&mut batch, &socket, 8, what), "room");
        assert_eq!(
            BatchLend::offer(&mut batch, &socket, 9, Priority::DEFAULT, true),
            PlaceOffer::Failed
        );
        assert!(ring.is_empty(), "nothing published, the claim let go");
        assert!(BatchLend::claim(&mut batch, &socket, 8, what), "room again");
        assert_eq!(
            BatchLend::offer(&mut batch, &socket, 8, Priority::DEFAULT, true),
            PlaceOffer::Sent,
            "CONTROL: a batch within its claim"
        );
    }

    /// A batch a window holds open is the ring's reservation; a frame of another lane commits it
    /// before claiming its own, so the reader takes the batches in the order their frames opened.
    /// Turned red by a claim of the second lane's batch while the first is held, which lets the
    /// first go, or by the first batch committed after the second.
    #[cfg(not(wz_ring_of_batches))]
    #[test]
    fn a_frame_of_another_lane_commits_the_open_batch_first() {
        let socket = Socket::with_room(8);
        let mut bytes = [0u8; 128];
        let ring = TxRing::<Cell<bool>>::over(&mut bytes);
        let mut place = SendPlace::new(RingBatch::over(&ring), limits(24), false);
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        for (reliable, bytes) in [(false, &b"a"[..]), (false, &b"b"[..]), (true, &b"c"[..])] {
            let body = body(bytes);
            let deadline = PushDeadline::new(!reliable, &waits(0));
            assert_eq!(
                place.push_riding(
                    &socket,
                    message(reliable, !reliable),
                    WireWriter::new(&body),
                    windowed,
                    &mut { deadline }
                ),
                Ok(PushOutcome::Pushed)
            );
        }
        assert!(ring.holds_reservation(), "the second lane's batch is open");
        place.flush(&socket, 1_000);
        assert!(!ring.holds_reservation());
        assert_eq!(
            drain(&ring),
            [frame(false, 0, &[b"a", b"b"]), frame(true, 0, &[b"c"])]
        );
    }

    /// A lender that answers as [`Lender`] does and notes of each offer whether it was of a batch
    /// a window filled (`BatchLend::offer_parked`).
    struct ParkLender {
        inner: Lender,
        parked: Vec<bool>,
    }

    impl BatchBytes for ParkLender {
        fn capacity(&self) -> usize {
            self.inner.capacity()
        }

        fn bytes(&mut self) -> &mut [u8] {
            self.inner.bytes()
        }

        fn written(&self, len: usize) -> &[u8] {
            self.inner.written(len)
        }
    }

    impl BatchLend<Socket> for ParkLender {
        fn claim(&mut self, wire: &Socket, want: usize, what: BatchFor) -> bool {
            self.inner.claim(wire, want, what)
        }

        fn offer(
            &mut self,
            wire: &Socket,
            len: usize,
            priority: Priority,
            reliable: bool,
        ) -> PlaceOffer {
            self.parked.push(false);
            self.inner.offer(wire, len, priority, reliable)
        }

        fn offer_parked(
            &mut self,
            wire: &Socket,
            len: usize,
            priority: Priority,
            reliable: bool,
        ) -> PlaceOffer {
            self.parked.push(true);
            self.inner.offer(wire, len, priority, reliable)
        }

        fn release(&mut self, wire: &Socket) {
            self.inner.release(wire);
        }
    }

    /// A batch a window filled, which the next message did not fit, is offered as one its link
    /// may leave in its ring for the batches behind it, and the batch the window's flush sends is
    /// offered as any; outside a window every batch is offered as any. Turned red by a filled
    /// batch offered as any (the call of `PlaceState::park_batch` in `push_within` taken out), or
    /// by a flush that parks.
    #[test]
    fn a_batch_a_window_filled_may_wait_for_the_batches_behind_it() {
        for in_window in [true, false] {
            let socket = Socket::with_room(8);
            let lender = ParkLender {
                inner: Lender::new(true),
                parked: Vec::new(),
            };
            let mut place = SendPlace::new(lender, limits(8), false);
            let ride = PlaceRide { in_window, ..ALONE };
            for bytes in [&b"abcd"[..], &b"efgh"[..], &b"ijkl"[..]] {
                let body = body(bytes);
                let deadline = PushDeadline::new(false, &waits(0));
                assert_eq!(
                    place.push_riding(
                        &socket,
                        message(true, false),
                        WireWriter::new(&body),
                        ride,
                        &mut { deadline }
                    ),
                    Ok(PushOutcome::Pushed)
                );
            }
            place.flush(&socket, 1_000);
            let expected: &[bool] = if in_window {
                &[true, true, false]
            } else {
                &[false, false, false]
            };
            assert_eq!(place.lend.parked, expected, "in a window: {in_window}");
            assert_eq!(
                socket.seen(),
                [
                    frame(true, 0, &[b"abcd"]),
                    frame(true, 1, &[b"efgh"]),
                    frame(true, 2, &[b"ijkl"])
                ],
                "the same frames, in order, either way"
            );
        }
    }

    /// The frames a place sends whole through one call of its lender
    /// (`BatchLend::send_whole`), where the build has that call.
    #[cfg(wz_whole_frames)]
    mod sent_whole {
        use super::*;
        use crate::send_place::WholeFrame;

        /// What the lender answers a frame sent whole.
        #[derive(Clone, Copy)]
        enum Answer {
            /// Its link lends bytes with its room, and writes the frame handed over where
            /// `written` says.
            Lends { written: bool },
            /// Its link has no room, or its writer went.
            Room(LinkRoom),
            /// It sends the frame through a claim, the room answered where `room_asked`.
            Claim { room_asked: bool },
            /// It lends fewer bytes than the frame.
            Short,
        }

        /// A lender that writes and hands over a frame sent whole as `answer` says, keeping
        /// each frame it handed over; every claim is its inner lender's.
        struct WholeLender {
            inner: Lender,
            answer: Answer,
            asks: usize,
            handed: Vec<Vec<u8>>,
        }

        impl BatchBytes for WholeLender {
            fn capacity(&self) -> usize {
                self.inner.capacity()
            }

            fn bytes(&mut self) -> &mut [u8] {
                self.inner.bytes()
            }

            fn written(&self, len: usize) -> &[u8] {
                self.inner.written(len)
            }
        }

        impl BatchLend<Socket> for WholeLender {
            fn claim(&mut self, wire: &Socket, want: usize, what: BatchFor) -> bool {
                self.inner.claim(wire, want, what)
            }

            fn offer(
                &mut self,
                wire: &Socket,
                len: usize,
                priority: Priority,
                reliable: bool,
            ) -> PlaceOffer {
                self.inner.offer(wire, len, priority, reliable)
            }

            fn release(&mut self, wire: &Socket) {
                self.inner.release(wire);
            }

            fn send_whole(
                &mut self,
                _wire: &Socket,
                _priority: Priority,
                _reliable: bool,
                want: usize,
                _deadline: &mut PushDeadline,
                frame: &mut dyn FnMut(&mut [u8]) -> Result<usize, CodecError>,
            ) -> WholeFrame {
                self.asks += 1;
                match self.answer {
                    Answer::Room(room) => WholeFrame::NoRoom(room),
                    Answer::Claim { room_asked } => WholeFrame::Claim { room_asked },
                    Answer::Short => {
                        let mut bytes = [0u8; 1];
                        assert_eq!(frame(&mut bytes[..]), Err(CodecError::BufferOverflow));
                        WholeFrame::Past
                    }
                    Answer::Lends { written } => {
                        let mut bytes = vec![0; want];
                        match frame(&mut bytes) {
                            Ok(len) => {
                                bytes.truncate(len);
                                self.handed.push(bytes);
                                WholeFrame::Handed {
                                    offered: if written {
                                        PlaceOffer::Sent
                                    } else {
                                        PlaceOffer::Failed
                                    },
                                    len,
                                }
                            }
                            Err(CodecError::BufferOverflow) => WholeFrame::Past,
                            Err(error) => WholeFrame::Refused(error),
                        }
                    }
                }
            }
        }

        /// A place of 24-byte batches over a lender that answers `answer`.
        fn whole(answer: Answer) -> SendPlace<WholeLender> {
            let lender = WholeLender {
                inner: Lender::new(true),
                answer,
                asks: 0,
                handed: Vec::new(),
            };
            SendPlace::new(lender, limits(24), false)
        }

        /// `bytes` pushed riding as `ride` says, within the wait its message's class has.
        fn send(
            place: &mut SendPlace<WholeLender>,
            socket: &Socket,
            message: PlaceMessage,
            bytes: &'static [u8],
            ride: PlaceRide,
        ) -> Result<PushOutcome, SendWireError> {
            let body = body(bytes);
            let deadline = PushDeadline::new(message.droppable, &waits(0));
            place.push_riding(socket, message, WireWriter::new(&body), ride, &mut {
                deadline
            })
        }

        /// A frame sent whole is written behind its numbered header and handed over in the one
        /// call of its lender, with no claim and no room asked apart, and the next frame takes the
        /// next number. Turned red by a push that claims (the call in `push_within` taken out) or
        /// a number left untaken (`PlaceState::left` in `handed_whole` taken out).
        #[test]
        fn a_frame_sent_whole_leaves_in_one_call_of_its_lender() {
            let socket = Socket::with_room(8);
            let mut place = whole(Answer::Lends { written: true });
            for bytes in [&b"a"[..], &b"b"[..]] {
                assert_eq!(
                    send(&mut place, &socket, message(true, false), bytes, ALONE),
                    Ok(PushOutcome::Pushed)
                );
            }
            assert_eq!(
                place.lend.handed,
                [frame(true, 0, &[b"a"]), frame(true, 1, &[b"b"])]
            );
            assert_eq!((place.lend.asks, place.lend.inner.claims), (2, 0));
            assert_eq!(socket.room_asks.get(), 0, "the room is the lender's to ask");
            assert!(socket.seen().is_empty(), "nothing goes by the wire's offer");
            assert_eq!(place.next_sn(Priority::DEFAULT, true), 2);
        }

        /// A frame sent whole the link has no room for takes no number, and one whose link's
        /// writer went is refused as such. Turned red by a number taken before the frame is
        /// handed over, or a refused frame sent through a claim.
        #[test]
        fn a_frame_sent_whole_with_no_room_takes_no_number() {
            let socket = Socket::with_room(8);
            let mut place = whole(Answer::Room(LinkRoom::Congested));
            assert_eq!(
                send(&mut place, &socket, message(true, false), b"a", ALONE),
                Ok(PushOutcome::Congested)
            );
            place.lend.answer = Answer::Room(LinkRoom::Gone);
            assert_eq!(
                send(&mut place, &socket, message(true, false), b"a", ALONE),
                Err(SendWireError::TransportUnavailable)
            );
            assert_eq!(place.next_sn(Priority::DEFAULT, true), 0);
            assert_eq!(place.lend.inner.claims, 0);
            assert!(socket.seen().is_empty());
        }

        /// A lender that sends the frame through a claim has it claimed and sent as before; where
        /// its link answered the room already, the room is not asked again. Turned red by the
        /// answered room asked a second time (`room_asked` dropped in `push_within`), or a frame
        /// lost on the way to its claim.
        #[test]
        fn a_frame_sent_whole_through_a_claim_asks_its_room_once() {
            for room_asked in [true, false] {
                let socket = Socket::with_room(8);
                let mut place = whole(Answer::Claim { room_asked });
                assert_eq!(
                    send(&mut place, &socket, message(true, false), b"a", ALONE),
                    Ok(PushOutcome::Pushed)
                );
                assert_eq!(socket.room_asks.get(), usize::from(!room_asked));
                assert_eq!(place.lend.inner.claims, 1);
                assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
                assert_eq!(place.next_sn(Priority::DEFAULT, true), 1);
            }
        }

        /// A frame past the bytes lent with the room is sent through a claim, its room asked again
        /// and its number the same. Turned red by a number taken for the frame that did not fit,
        /// or the frame answered as lost.
        #[test]
        fn a_frame_sent_whole_past_its_bytes_is_claimed_again() {
            let socket = Socket::with_room(8);
            let mut place = whole(Answer::Short);
            assert_eq!(
                send(&mut place, &socket, message(true, false), b"a", ALONE),
                Ok(PushOutcome::Pushed)
            );
            assert_eq!((place.lend.asks, place.lend.inner.claims), (1, 1));
            assert_eq!(socket.room_asks.get(), 1);
            assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
        }

        /// A frame sent whole the link did not write is given up, its number the next frame's, and
        /// its message answered lost, and counted so where the build counts losses. Turned red by a
        /// frame the link failed answered or counted as sent, or one that takes a number.
        #[test]
        fn a_frame_sent_whole_the_link_did_not_write_is_given_up() {
            let socket = Socket::with_room(8);
            let mut place = whole(Answer::Lends { written: false });
            assert_eq!(
                send(&mut place, &socket, message(true, false), b"a", ALONE),
                Ok(PushOutcome::Lost)
            );
            assert_eq!(socket.given_up.get(), 1);
            #[cfg(feature = "link-loss-count")]
            assert_eq!(socket.lost.get(), 1);
            assert_eq!(place.next_sn(Priority::DEFAULT, true), 0);
        }

        /// A frame a window holds open, and one whose sender holds the link's room, are claimed
        /// and not sent whole. Turned red by either sent whole, which leaves a window's frame
        /// with nothing to join, or asks room its sender holds.
        #[test]
        fn a_window_or_a_held_room_is_not_sent_whole() {
            for ride_as in [
                PlaceRide {
                    in_window: true,
                    ..ALONE
                },
                PlaceRide {
                    reserved: true,
                    ..ALONE
                },
            ] {
                let socket = Socket::with_room(8);
                let mut place = whole(Answer::Lends { written: true });
                assert_eq!(
                    send(&mut place, &socket, message(true, false), b"a", ride_as),
                    Ok(PushOutcome::Pushed)
                );
                assert_eq!((place.lend.asks, place.lend.inner.claims), (0, 1));
            }
        }
    }

    /// A lender over a buffer of its own that lends it only while `lends` says so, and checks
    /// that the place claims it once per batch and ends each claim once.
    struct Lender {
        bytes: Vec<u8>,
        lends: bool,
        claims: usize,
        releases: usize,
        out: bool,
        /// What each claim was for, in turn.
        claimed_for: Vec<BatchFor>,
        /// What each claim that lent asked for and how many bytes, in turn.
        wants: Vec<(BatchKind, usize)>,
        /// How many of its bytes a claim is lent, which may end before the batch does.
        lent: usize,
        /// How many claims it lends its bytes to.
        lends_up_to: usize,
    }

    impl Lender {
        fn new(lends: bool) -> Self {
            Self {
                bytes: vec![0; 64],
                lends,
                claims: 0,
                releases: 0,
                out: false,
                claimed_for: Vec::new(),
                wants: Vec::new(),
                lent: 64,
                lends_up_to: usize::MAX,
            }
        }
    }

    impl BatchBytes for Lender {
        fn capacity(&self) -> usize {
            self.bytes.len()
        }

        fn bytes(&mut self) -> &mut [u8] {
            assert!(self.out, "a write into bytes not claimed");
            &mut self.bytes[..self.lent]
        }

        fn written(&self, len: usize) -> &[u8] {
            &self.bytes[..len.min(self.lent)]
        }

        fn reopened(&mut self, what: BatchFor) {
            assert!(self.out, "a reopen of bytes not claimed");
            self.claimed_for.push(what);
        }
    }

    impl BatchLend<Socket> for Lender {
        fn claim(&mut self, _wire: &Socket, want: usize, what: BatchFor) -> bool {
            assert!(!self.out, "a claim while the bytes are claimed");
            self.claimed_for.push(what);
            let lends = self.lends && self.claims < self.lends_up_to;
            if lends {
                self.claims += 1;
                self.out = true;
                self.wants.push((what.kind, want));
            }
            lends
        }

        fn offer(
            &mut self,
            wire: &Socket,
            len: usize,
            priority: Priority,
            reliable: bool,
        ) -> PlaceOffer {
            assert!(self.out, "an offer of bytes not claimed");
            let offered = wire.offer(&self.bytes[..len], priority, reliable);
            if offered != PlaceOffer::Full {
                self.out = false;
            }
            offered
        }

        fn release(&mut self, _wire: &Socket) {
            assert!(self.out, "a release of bytes not claimed");
            self.out = false;
            self.releases += 1;
        }
    }

    /// The deadline a sender makes late is made by the message that opens a frame, once, and by
    /// none that joins it. Turned red by a push that asks for the deadline before it looks for a
    /// frame to join, or that makes it at each ask.
    #[test]
    fn only_a_message_that_opens_a_frame_makes_its_deadline() {
        let conf = waits(5);
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let makes = Cell::new(0);
        for (bytes, made_by) in [(&b"a"[..], 1), (&b"b"[..], 0), (&b"c"[..], 0)] {
            makes.set(0);
            let make = || {
                makes.set(makes.get() + 1);
                PushDeadline::new(false, &conf)
            };
            let body = body(bytes);
            assert_eq!(
                place.push_riding(
                    &socket,
                    message(true, false),
                    WireWriter::new(&body),
                    windowed,
                    &mut LateDeadline::new(false, make, &mut None),
                ),
                Ok(PushOutcome::Pushed)
            );
            assert_eq!(makes.get(), made_by, "{bytes:?}");
        }
        assert!(!place.flush(&socket, 1_000), "nothing lost");
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a", b"b", b"c"])]);
    }

    /// Pushes on a link that answers its room at once, in a build that sends each frame through a
    /// claim: one that sends a frame whole hands its lender the message's deadline.
    #[cfg(not(wz_whole_frames))]
    mod answers_at_once {
        use super::*;

        /// A link that answers its room at once.
        struct AtOnce<'a>(&'a Socket);

        impl PlaceWire for AtOnce<'_> {
            fn offer(&self, datagram: &[u8], priority: Priority, reliable: bool) -> PlaceOffer {
                self.0.offer(datagram, priority, reliable)
            }

            fn wait_room(&self, _wait_us: u64) -> Waited {
                unreachable!("a link that answers at once is not waited for")
            }

            fn ended(&self) -> bool {
                self.0.ended()
            }

            fn frame_room(&self, priority: Priority, reliable: bool, wait: RoomWait) -> RoomAnswer {
                self.0.frame_room(priority, reliable, wait)
            }

            fn waits_for_room(&self) -> bool {
                false
            }
        }

        /// The one buffer of a build whose links take every batch they are offered.
        struct NeverFull(OwnBatch<Vec<u8>>);

        impl BatchBytes for NeverFull {
            fn capacity(&self) -> usize {
                self.0.capacity()
            }

            fn bytes(&mut self) -> &mut [u8] {
                self.0.bytes()
            }

            fn written(&self, len: usize) -> &[u8] {
                self.0.written(len)
            }
        }

        impl<W: PlaceWire> BatchLend<W> for NeverFull {
            const OFFERS_FULL: bool = false;

            fn claim(&mut self, wire: &W, want: usize, what: BatchFor) -> bool {
                self.0.claim(wire, want, what)
            }

            fn offer(
                &mut self,
                wire: &W,
                len: usize,
                priority: Priority,
                reliable: bool,
            ) -> PlaceOffer {
                self.0.offer(wire, len, priority, reliable)
            }

            fn release(&mut self, wire: &W) {
                BatchLend::<W>::release(&mut self.0, wire);
            }
        }

        /// A message that opens a frame on a link that answers its room at once makes no deadline: its
        /// ask waits for nothing and says whether the message may be dropped, and one that finds no room
        /// is congested. The CONTROL is the same message on a link that may be waited for, whose ask
        /// is its deadline's. Turned red by a push that makes the deadline before it asks its wire
        /// whether it waits, or by an ask at once of the other kind.
        #[test]
        fn a_frame_on_a_link_that_answers_at_once_makes_no_deadline() {
            let conf = waits(5);
            let send = |socket: &Socket, at_once: bool, droppable: bool| {
                let mut place =
                    SendPlace::<_>::new(NeverFull(OwnBatch::new(vec![0; 256])), limits(64), false);
                let makes = Cell::new(0);
                let make = || {
                    makes.set(makes.get() + 1);
                    PushDeadline::new(droppable, &conf)
                };
                let body = body(b"a");
                let (message, body) = (message(true, droppable), WireWriter::new(&body));
                let mut made = None;
                let deadline = &mut LateDeadline::new(droppable, make, &mut made);
                let pushed = if at_once {
                    place.push_riding(&AtOnce(socket), message, body, ALONE, deadline)
                } else {
                    place.push_riding(socket, message, body, ALONE, deadline)
                };
                (pushed.expect("no chain is refused"), makes.get())
            };
            for (droppable, at_once, waited) in [
                (
                    true,
                    RoomWait::Drop { wait_us: 0 },
                    RoomWait::Drop { wait_us: 5 },
                ),
                (
                    false,
                    RoomWait::Block { wait_us: 0 },
                    RoomWait::Block { wait_us: 1_000_000 },
                ),
            ] {
                let socket = Socket::with_room(8);
                assert_eq!(
                    send(&socket, true, droppable),
                    (PushOutcome::Pushed, 0),
                    "no deadline"
                );
                assert_eq!(
                    send(&socket, false, droppable),
                    (PushOutcome::Pushed, 1),
                    "CONTROL: a link waited for"
                );
                assert_eq!(*socket.asked.borrow(), [at_once, waited]);
                socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
                assert_eq!(
                    send(&socket, true, droppable),
                    (PushOutcome::Congested, 0),
                    "no room, asked once"
                );
                assert_eq!(socket.seen().len(), 2, "nothing of it left");
            }
        }
    }

    /// Each claim names the lane of the frame it opens with and what that frame is: one sent
    /// whole, one a window holds open, a fragment; the bytes of a frame a message did not fit are
    /// opened again as its first fragment, not let go and claimed anew. Turned red by a claim
    /// that names another lane or kind, which a lender that counts by kind reads wrong, or by a
    /// chain that releases the frame's bytes before its first fragment.
    #[test]
    fn each_claim_names_the_frame_it_opens_with() {
        let socket = Socket::with_room(16);
        let mut place = SendPlace::new(Lender::new(true), limits(24), false);
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let body = body(b"a");
        let deadline = PushDeadline::new(true, &waits(0));
        assert_eq!(
            place.push_riding(
                &socket,
                message(false, true),
                WireWriter::new(&body),
                windowed,
                &mut { deadline }
            ),
            Ok(PushOutcome::Pushed)
        );
        place.flush(&socket, 1_000);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Pushed
        );
        let lane = |reliable, kind| BatchFor {
            priority: Priority::DEFAULT,
            reliable,
            kind,
            #[cfg(feature = "room-promises")]
            promised: false,
        };
        #[cfg(feature = "transport-fragmentation")]
        {
            assert_eq!(
                push(
                    &mut place,
                    &socket,
                    message(true, false),
                    b"0123456789abcdefghijklmnopqrstuvwxyz"
                ),
                PushOutcome::Pushed
            );
            assert!(place.lend.claimed_for.len() > 4, "a claim per fragment");
            assert_eq!(
                place.lend.claimed_for[2],
                lane(true, BatchKind::Frame),
                "the frame it did not fit"
            );
            assert!(place.lend.claimed_for[3..]
                .iter()
                .all(|what| *what == lane(true, BatchKind::Fragment)));
            assert_eq!(
                place.lend.claims,
                place.lend.claimed_for.len() - 1,
                "the first fragment reopens the frame's bytes"
            );
        }
        assert_eq!(
            place.lend.claimed_for[..2],
            [lane(false, BatchKind::Batch), lane(true, BatchKind::Frame)]
        );
    }

    /// A frame whose room its sender holds is claimed under that promise, which its bytes are then
    /// lent under; a frame whose room is asked with its bytes is not (the CONTROL). Turned red by a
    /// claim that names no promise for a reserved message (`RoomAsk::not_with_bytes` not asked
    /// with the ride's `reserved`), whose frame its link then lends past the promise and refuses.
    #[cfg(feature = "room-promises")]
    #[test]
    fn a_frame_whose_room_its_sender_holds_is_claimed_under_the_promise() {
        let socket = Socket::with_room(16);
        let mut place = SendPlace::new(Lender::new(true), limits(24), false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        let reserved = PlaceRide {
            reserved: true,
            ..ALONE
        };
        let body = body(b"b");
        assert_eq!(
            place.push_riding(
                &socket,
                message(true, false),
                WireWriter::new(&body),
                reserved,
                &mut PushDeadline::covered(false, &waits(0))
            ),
            Ok(PushOutcome::Pushed)
        );
        let promised: Vec<bool> = place
            .lend
            .claimed_for
            .iter()
            .map(|what| what.promised)
            .collect();
        assert_eq!(promised, [false, true], "CONTROL first, then the reserved");
    }

    /// A fragment after the first claims the bytes it can take on the wire, no more than the
    /// batch, and not the batch: the short last fragment of a chain asks for fewer bytes than a
    /// batch, so a lender with slots of several sizes lends it a slot of its size. Turned red by a
    /// fragment that claims the whole batch, which held a batch-sized slot for every fragment and
    /// left a chain waiting for one more such slot than its link lends.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_fragment_claims_its_own_bytes_and_not_the_batch() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let socket = Socket::with_room(16);
        let mut place = SendPlace::new(Lender::new(true), limits(24), false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), LONG),
            PushOutcome::Pushed
        );
        let fragments: Vec<usize> = place
            .lend
            .wants
            .iter()
            .filter(|(kind, _)| *kind == BatchKind::Fragment)
            .map(|&(_, want)| want)
            .collect();
        assert!(fragments.len() >= 2, "a chain past its first fragment");
        assert!(
            fragments.iter().all(|&want| want <= 24),
            "no fragment asks past the batch: {fragments:?}"
        );
        let (last, full) = fragments.split_last().expect("fragments");
        assert!(
            full.iter().all(|&want| want == 24),
            "a whole chunk with its header fills the batch: {fragments:?}"
        );
        assert!(
            *last < 24,
            "the last fragment asks for its own bytes: {fragments:?}"
        );
    }

    /// A lender with no bytes free leaves the message congested, nothing of it written or sent and
    /// no number taken; once it lends, the message leaves numbered as it would have been. Turned
    /// red by a place that writes before its lender lends, or takes a number for a message it
    /// has no bytes for.
    #[test]
    fn a_lender_with_no_bytes_free_leaves_the_message_congested() {
        let socket = Socket::with_room(8);
        let mut place = SendPlace::new(Lender::new(false), limits(64), false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Congested
        );
        assert!(socket.seen().is_empty());
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0, "no number taken");
        place.lend.lends = true;
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen(), [frame(true, 0, &[b"a"])]);
        assert_eq!((place.lend.claims, place.lend.out), (1, false));
    }

    /// A frame that does not fit bytes its lender lent short of the batch is not cut into a chain:
    /// the claim is let go and the lender answers, here as one with no bytes free, nothing sent
    /// and no number taken; in bytes that hold the batch the same message leaves. Turned red by a
    /// place that chains a message past bytes shorter than the batch, or keeps their claim.
    #[test]
    fn a_frame_past_bytes_lent_short_of_the_batch_is_the_lenders_to_answer() {
        let socket = Socket::with_room(8);
        let mut place = SendPlace::new(Lender::new(true), limits(24), false);
        place.lend.lent = 8;
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"0123456789"),
            PushOutcome::Congested
        );
        assert!(socket.seen().is_empty());
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0, "no number taken");
        assert_eq!(
            (place.lend.claims, place.lend.releases, place.lend.out),
            (1, 1, false),
            "the short claim let go"
        );
        place.lend.lent = 64;
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"0123456789"),
            PushOutcome::Pushed,
            "CONTROL: bytes that hold the batch"
        );
        assert_eq!(socket.seen().len(), 1);
    }

    /// Each claim ends once: a datagram the socket took ends it, a body its codec refuses lets
    /// the bytes go, a datagram the socket has no room for keeps them while it is kept and lets
    /// them go where it is given up. Turned red by a claim the place leaves open, ends twice, or
    /// ends while it keeps the datagram written in it.
    #[test]
    #[cfg(wz_place_keeps)]
    fn each_claim_on_the_lenders_bytes_ends_once() {
        let socket = Socket::with_room(1);
        let mut place = SendPlace::new(Lender::new(true), limits(64), true);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed
        );
        assert_eq!(
            (place.lend.claims, place.lend.releases, place.lend.out),
            (1, 0, false),
            "the socket took it"
        );
        let refuses = |_: &mut Layout<'_>| Err(CodecError::InvalidUtf8);
        assert_eq!(
            place.push(
                &socket,
                message(true, false),
                WireWriter::new(&refuses),
                &waits(0)
            ),
            Ok(PushOutcome::Refused(CodecError::InvalidUtf8))
        );
        assert_eq!(
            (place.lend.claims, place.lend.releases, place.lend.out),
            (2, 1, false),
            "the refused body let the bytes go"
        );
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"b"),
            PushOutcome::Pushed
        );
        assert!(place.holds());
        assert!(place.lend.out, "the kept datagram keeps its bytes");
        socket.room.set(1);
        assert!(!place.offer_held(&socket));
        assert_eq!(
            (place.lend.claims, place.lend.releases, place.lend.out),
            (3, 1, false),
            "it left"
        );

        let mut gives_up = SendPlace::new(Lender::new(true), limits(64), false);
        assert_eq!(
            push(&mut gives_up, &socket, message(false, true), b"c"),
            PushOutcome::Congested
        );
        assert_eq!(socket.given_up.get(), 1);
        assert_eq!(
            (
                gives_up.lend.claims,
                gives_up.lend.releases,
                gives_up.lend.out
            ),
            (1, 1, false),
            "the datagram given up let the bytes go"
        );
    }

    /// A datagram the socket has no room for, on a place that keeps none, is given up where its
    /// message may not wait for the socket (a droppable one, which waits nothing here), and the push
    /// that handed it answers congested: what the link let go of is not answered sent, as
    /// zenoh-pico's send answers the write its socket refused
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`). Turned red by a
    /// given-up datagram answered pushed (`PlaceState::pushed`).
    #[test]
    fn a_datagram_given_up_for_room_answers_its_push_congested() {
        let socket = Socket::with_room(1);
        let mut place = SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"a"),
            PushOutcome::Pushed,
            "CONTROL: the socket had room"
        );
        assert_eq!(
            push(&mut place, &socket, message(true, true), b"b"),
            PushOutcome::Congested
        );
        assert_eq!(
            socket.given_up.get(),
            1,
            "CONTROL: the socket refused it and it was given up"
        );
        socket.room.set(1);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"c"),
            PushOutcome::Pushed,
            "the next message leaves"
        );
        assert_eq!(socket.seen().len(), 2, "the first and the third left");
    }

    /// A new frame asks its link for room before it is numbered: a link with no room leaves the
    /// message congested and one whose writer went refuses it, nothing written or numbered either
    /// way; a sender that holds the room asks none. The CONTROL: a link with room takes the frame
    /// at the number the refused ones did not take. Turned red by a frame numbered before its
    /// room is asked, a gone link answered as congested, or a reserved message that asks.
    #[test]
    fn a_new_frame_asks_its_link_for_room_before_it_is_numbered() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        socket.rooms.borrow_mut().extend([
            LinkRoom::Congested,
            LinkRoom::Gone,
            LinkRoom::Congested,
        ]);
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"a", ALONE),
            Ok(PushOutcome::Congested)
        );
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"a", ALONE),
            Err(SendWireError::TransportUnavailable)
        );
        assert!(socket.seen().is_empty());
        assert_eq!(place.next_sn(Priority::DEFAULT, true), 0, "no number taken");
        let reserved = PlaceRide {
            reserved: true,
            ..ALONE
        };
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"a", reserved),
            Ok(PushOutcome::Pushed)
        );
        assert_eq!(
            socket.room_asks.get(),
            2,
            "the reserved message asked nothing"
        );
        socket.rooms.borrow_mut().clear();
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"b", ALONE),
            Ok(PushOutcome::Pushed),
            "CONTROL"
        );
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"a"]), frame(true, 1, &[b"b"])]
        );
    }

    /// A message its sender says rides a window joins the open frame of its lane whatever the
    /// place's own window, and asks no room for it; one that rides none sends the open frame
    /// ahead of its own. Turned red by a join read off the place's own window, or a message that
    /// overtakes the open frame.
    #[test]
    fn a_message_riding_its_senders_window_joins_the_open_frame() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        for bytes in [b"a", b"b"] {
            assert_eq!(
                ride(&mut place, &socket, message(true, false), bytes, windowed),
                Ok(PushOutcome::Pushed)
            );
        }
        assert!(socket.seen().is_empty(), "the window holds the frame");
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"c", ALONE),
            Ok(PushOutcome::Pushed)
        );
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"a", b"b"]), frame(true, 1, &[b"c"])]
        );
        assert_eq!(socket.room_asks.get(), 2, "one ask for each frame opened");
    }

    /// A frame the link fails as a message that joins none sends it ahead of its own is told with
    /// that message, which goes no further. The CONTROL is the same two with no failure. Turned red
    /// by a push that answers for its own frame alone, or sends it all the same.
    #[test]
    fn a_frame_lost_ahead_of_a_message_is_told_with_it() {
        for fails in [false, true] {
            let socket = Socket::with_room(8);
            if fails {
                socket.fail_offers.borrow_mut().push(0);
            }
            let mut place = place(64, false);
            let windowed = PlaceRide {
                in_window: true,
                ..ALONE
            };
            assert_eq!(
                ride(&mut place, &socket, message(true, false), b"a", windowed),
                Ok(PushOutcome::Pushed),
                "the window holds the frame"
            );
            assert_eq!(
                ride(&mut place, &socket, message(true, false), b"b", ALONE),
                Ok(if fails {
                    PushOutcome::Lost
                } else {
                    PushOutcome::Pushed
                })
            );
            let sent = [frame(true, 0, &[b"a"]), frame(true, 1, &[b"b"])];
            assert_eq!(socket.seen(), if fails { &[][..] } else { &sent[..] });
        }
    }

    /// A message of a window joins the frame its lane holds open asking nothing of what a frame's
    /// opening asks: no room of the link, no number. A message of another lane joins nothing and
    /// opens a frame of its own, asking its room. Turned red by a join that asks the link for room
    /// or takes a number, or by a message joining another lane's frame.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_message_of_a_window_joins_the_open_frame_asking_nothing() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let socket = Socket::with_room(8);
        let mut place = place(16, false);
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"a", windowed),
            Ok(PushOutcome::Pushed),
            "CONTROL: the window's frame opens"
        );
        let asks = socket.room_asks.get();
        let numbered = place.next_sn(Priority::DEFAULT, true);
        assert_eq!(
            ride(&mut place, &socket, message(true, false), b"b", windowed),
            Ok(PushOutcome::Pushed)
        );
        assert_eq!(socket.room_asks.get(), asks, "no room asked");
        assert_eq!(
            place.next_sn(Priority::DEFAULT, true),
            numbered,
            "no number taken"
        );
        assert_eq!(
            ride(&mut place, &socket, message(false, false), b"c", windowed),
            Ok(PushOutcome::Pushed)
        );
        assert!(
            socket.room_asks.get() > asks,
            "another lane's message opens a frame, asking its room"
        );
        place.flush(&socket, 1_000);
        assert_eq!(
            socket.seen(),
            [frame(true, 0, &[b"a", b"b"]), frame(false, 0, &[b"c"])]
        );
    }

    /// The place counts the messages of the frame open in it: none before one opens, one more
    /// for each that joins it, one again where a message of the other channel opens its own, and
    /// none once the frame left. Turned red by a message that joins uncounted, or a count that
    /// outlives its frame.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn the_open_frames_messages_are_counted_until_it_leaves() {
        let socket = Socket::with_room(8);
        let mut place = place(64, false);
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        assert_eq!(place.open_messages(), 0);
        for (reliable, counted) in [(true, 1), (true, 2), (false, 1)] {
            assert_eq!(
                ride(
                    &mut place,
                    &socket,
                    message(reliable, false),
                    b"a",
                    windowed
                ),
                Ok(PushOutcome::Pushed)
            );
            assert_eq!(place.open_messages(), counted);
        }
        place.flush(&socket, 1_000);
        assert_eq!(place.open_messages(), 0, "the frame left");
    }

    /// Each fragment after a chain's first asks its link for room: one with none cuts the chain
    /// there, the blocking message's expiry, the fragments before it gone and, where the build
    /// carries it, the stop fragment at the cut's number after them, and a link whose writer went
    /// refuses the rest; a sender that
    /// holds every frame's room asks none. The CONTROL is the chain the link has room for, which
    /// leaves whole. Turned red by a chain that asks only for its first frame's room, or a covered
    /// chain that asks.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn each_fragment_after_the_first_asks_its_link_for_room() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let socket = Socket::with_room(64);
        let uncredited = TxQueueConf {
            fragment_credit: false,
            ..waits(0)
        };
        let mut place = SendPlace::new(OwnBatch::new(vec![0; 256]), limits(24), false);
        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Free, LinkRoom::Congested]);
        assert_eq!(
            ride_within(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                ALONE,
                &uncredited
            ),
            Ok(PushOutcome::ChainExpired)
        );
        // The stop fragment the cut sends, where the build carries one, and the number before it.
        let stop = u64::from(cfg!(feature = "tx-fragment-credit"));
        assert_eq!(
            socket.seen().len() as u64,
            2 + stop,
            "the fragments before the cut"
        );
        assert_eq!(
            place.next_sn(Priority::DEFAULT, true),
            crate::sn::from_wire(2 + 2 * stop)
        );

        socket
            .rooms
            .borrow_mut()
            .extend([LinkRoom::Free, LinkRoom::Free, LinkRoom::Gone]);
        assert_eq!(
            ride_within(
                &mut place,
                &socket,
                message(true, false),
                LONG,
                ALONE,
                &uncredited
            ),
            Err(SendWireError::TransportUnavailable)
        );
        assert_eq!(
            socket.seen().len() as u64,
            4 + stop,
            "two fragments more, then the gone link"
        );

        let asks = socket.room_asks.get();
        let body = body(LONG);
        let covered = PushDeadline::covered(false, &uncredited);
        let reserved = PlaceRide {
            reserved: true,
            ..ALONE
        };
        socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
        assert_eq!(
            place.push_riding(
                &socket,
                message(true, false),
                WireWriter::new(&body),
                reserved,
                &mut { covered }
            ),
            Ok(PushOutcome::Pushed),
            "CONTROL: a chain whose room is held leaves whole"
        );
        assert_eq!(socket.room_asks.get(), asks, "and asks nothing");
    }

    /// One sender at a time is inside the place: a second, here the same task from inside the
    /// first, is answered that it is held and does not reach the place, and once the first left
    /// the next gets in. Turned red by a cell that lets the second in.
    #[test]
    fn a_sender_inside_the_place_keeps_a_second_out() {
        let cell: SendCell<Cell<u64>, OwnBatch<Vec<u8>>> = SendCell::new(place(64, false));
        assert!(!cell.busy());
        let inner = cell.try_with(|_| (cell.busy(), cell.try_with(|_| ()).is_some()));
        assert_eq!(inner, Some((true, false)));
        assert!(!cell.busy());
        assert_eq!(cell.try_with(|place| place.holds()), Some(false));
    }

    /// A batch the socket did not take loses every message its frame held, counted once, and a
    /// batch that left loses none; a stop fragment, which carries no message, loses none. Turned
    /// red by a message that joined the open frame left out of the count, a batch counted lost
    /// when it left, or a count carried into the next batch.
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn lost_messages_of_a_batch_given_up_are_each_counted_once() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let socket = Socket::with_room(8);
        let mut window = place(64, false);
        for bytes in [b"a", b"b", b"c"] {
            assert_eq!(
                ride(&mut window, &socket, message(true, false), bytes, windowed),
                Ok(PushOutcome::Pushed)
            );
        }
        socket.fail.set(true);
        assert!(window.flush(&socket, 1_000));
        assert_eq!(socket.lost.get(), 3, "each message of the frame");
        assert_eq!(
            ride(&mut window, &socket, message(true, false), b"d", ALONE),
            Ok(PushOutcome::Lost)
        );
        assert_eq!(socket.lost.get(), 4, "nothing carried into the next batch");

        let socket = Socket::with_room(8);
        socket.fail.set(true);
        let mut place = place(16, false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"ab"),
            PushOutcome::Lost
        );
        assert_eq!(socket.given_up.get(), 1, "its batch given up");
        assert_eq!(socket.lost.get(), 1, "the message of its frame");
        socket.fail.set(false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), b"cd"),
            PushOutcome::Pushed
        );
        assert_eq!(socket.seen().len(), 1, "CONTROL: the next batch left");
        assert_eq!(socket.lost.get(), 1, "a batch that left loses nothing");
    }

    /// A batch lost with the link it was to leave by loses every message its frame held, none of
    /// them the answer of a push, with the bytes of that frame, and nothing is left to lose after.
    /// The CONTROL is the same frame left to its flush, which loses as many. Turned red by a batch
    /// forgotten with what it held (`SendPlace::lose_batch_with_link`).
    #[cfg(all(
        feature = "link-loss-count",
        feature = "transport-batching",
        feature = "transport-tx-lend",
        feature = "session-unicast"
    ))]
    #[test]
    fn lost_messages_of_a_batch_lost_with_its_link_are_all_of_its_frame() {
        let socket = Socket::with_room(8);
        let window = || {
            let mut window = place(64, false);
            window.batch_start();
            for bytes in [b"a", b"b", b"c"] {
                assert_eq!(
                    push(&mut window, &socket, message(true, false), bytes),
                    PushOutcome::Pushed
                );
            }
            window
        };
        let mut flushed = window();
        socket.fail.set(true);
        assert!(flushed.flush(&socket, 1_000));
        assert_eq!(socket.lost.get(), 3, "CONTROL: the frame its link failed");

        let mut left = window();
        let held = left.batch_len();
        let lost = left.lose_batch_with_link();
        assert_eq!((lost.all, lost.own, lost.bytes), (3, 0, held));
        let after = left.lose_batch_with_link();
        assert_eq!((after.all, after.own, after.bytes), (0, 0, 0));
        assert!(!left.flush(&socket, 1_000), "nothing of it is left to send");
        assert_eq!(socket.lost.get(), 3, "and none is counted again");
    }

    /// A held reply is one message, and the only one its link's read holds; a pair is two, a
    /// group's ask three to five, and none of those of a hold. Turned red by a ride read as another
    /// (`Rides::is_held`, `Rides::messages`).
    #[test]
    fn a_ride_says_how_many_messages_it_lays_out_and_whether_it_is_held() {
        assert_eq!(Rides::Alone.messages(), 1);
        #[cfg(feature = "transport-batching")]
        {
            assert!(!Rides::Alone.is_held());
            assert!(Rides::HeldReply.is_held());
            assert_eq!(Rides::HeldReply.messages(), 1);
        }
        #[cfg(all(wz_key_beside, feature = "link-loss-count"))]
        {
            for (rides, messages) in [
                (Rides::Pair, 2),
                (Rides::Three, 3),
                (Rides::Four, 4),
                (Rides::Five, 5),
                (Rides::Six, 6),
            ] {
                assert_eq!(rides.messages(), messages);
                #[cfg(feature = "transport-batching")]
                assert!(!rides.is_held());
            }
        }
    }

    /// A message whose body lays out two is two messages of its frame: two lost with the frame it
    /// is alone in, the frame it joins and the frame before its own that failed, and none of them
    /// where its push is answered the room it lacked, which its sender counts. The CONTROL is the
    /// message of one. Turned red by a pair counted as one where the frame is opened, joined or
    /// answered (`Rides::messages`).
    #[cfg(all(wz_key_beside, feature = "link-loss-count"))]
    #[test]
    fn lost_messages_of_a_pair_are_two() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let one = message(true, false);
        let pair = PlaceMessage {
            rides: Rides::Pair,
            ..one
        };
        for (batch, held) in [
            (&[one, one][..], 2),
            (&[pair], 2),
            (&[one, pair], 3),
            (&[pair, one, pair], 5),
        ] {
            let socket = Socket::with_room(8);
            let mut window = place(64, false);
            for message in batch {
                assert_eq!(
                    ride(&mut window, &socket, *message, b"a", windowed),
                    Ok(PushOutcome::Pushed)
                );
            }
            socket.fail.set(true);
            assert!(window.flush(&socket, 1_000));
            assert_eq!(socket.lost.get(), held);
            assert_eq!(
                ride(&mut window, &socket, pair, b"d", ALONE),
                Ok(PushOutcome::Lost)
            );
            assert_eq!(socket.lost.get(), held + 2, "alone in its frame");
        }
        let socket = Socket::with_room(8);
        socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
        let droppable = PlaceMessage {
            rides: Rides::Pair,
            ..message(true, true)
        };
        assert_eq!(
            push(&mut place(64, false), &socket, droppable, b"a"),
            PushOutcome::Congested
        );
        assert_eq!(socket.lost.get(), 0, "its sender's to count");
    }

    /// Which fragment the batch is and whether its chain lost one are kept apart in their byte:
    /// each is read back as it was said, whatever the other says.
    #[cfg(all(
        wz_place_loss,
        feature = "transport-fragmentation",
        any(feature = "transport-tx-lend", feature = "alloc"),
        wz_data_send
    ))]
    #[test]
    fn a_chains_loss_and_its_batchs_fragment_are_kept_apart() {
        for lost in [false, true] {
            let mut chain = super::ChainLoss::default();
            chain.set_lost(lost);
            assert_eq!(chain.take_fragment(), None);
            for more in [true, false] {
                chain.is_fragment(!more, !more);
                chain.is_fragment(more, more);
                assert_eq!(chain.lost(), lost);
                assert_eq!(chain.take_fragment(), Some(more));
                assert_eq!(chain.take_fragment(), None);
                assert_eq!(chain.lost(), lost);
            }
            chain.is_fragment(true, true);
            chain.set_lost(!lost);
            assert_eq!((chain.take_fragment(), chain.lost()), (Some(true), !lost));
        }
    }

    /// A link is told of each fragment where it stands in its chain: the last is its message's, unless
    /// the chain lost one before it, and a frame that holds no message, a chain's stop, is none. Turned
    /// red by a first fragment told as one behind another, which the end of a cut chain is known by, or
    /// by a last one told as its message where the place counts that lost.
    #[cfg(all(feature = "link-loss-count", feature = "transport-fragmentation"))]
    #[test]
    fn a_link_is_told_where_each_fragment_stands_in_its_chain() {
        use crate::link::{Carried, ChainPlace};

        let of = |place| Carried::fragment(place, Priority::DEFAULT);
        #[cfg(feature = "link-loss-detail")]
        let data = |carried: Carried| carried.of_data(1);
        #[cfg(not(feature = "link-loss-detail"))]
        let data = |carried: Carried| carried;
        let mut loss = super::BatchLoss::default();
        #[cfg(feature = "link-loss-detail")]
        {
            loss.writes_data = true;
        }
        let mut told = |first, more, lost| {
            loss.fragment(first, more);
            loss.chain.set_lost(lost);
            loss.carries(0, Priority::DEFAULT)
        };
        assert_eq!(told(true, true, false), of(ChainPlace::First));
        assert_eq!(told(false, true, false), of(ChainPlace::Later));
        assert_eq!(told(false, false, false), data(of(ChainPlace::Last)));
        assert_eq!(told(false, false, true), of(ChainPlace::Later));
        assert_eq!(told(true, false, false), data(Carried::messages(1)));
        loss.opened();
        assert_eq!(
            loss.carries(0, Priority::DEFAULT),
            Carried::messages(0),
            "a stop"
        );
        assert_eq!(
            loss.carries(2, Priority::DEFAULT),
            data(Carried::messages(2))
        );
    }

    /// A message sent as a chain of fragments is lost once a fragment of it is, and counted once
    /// however many of its fragments are lost, the last among them or not. The CONTROL is the
    /// chain that loses none. Turned red by a lost fragment counted as a message of its own, or a
    /// chain whose last fragment left counted whole.
    #[cfg(all(feature = "link-loss-count", feature = "transport-fragmentation"))]
    #[test]
    fn lost_messages_of_a_chain_lost_in_part_are_one() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let chain = |fail: &[usize]| {
            let socket = Socket::with_room(16);
            socket.fail_offers.borrow_mut().extend_from_slice(fail);
            let mut place = place(24, false);
            let answered = if fail.is_empty() {
                PushOutcome::Pushed
            } else {
                PushOutcome::Lost
            };
            assert_eq!(
                push(&mut place, &socket, message(true, false), LONG),
                answered
            );
            let offered = socket.lanes.borrow().len();
            (offered, socket.lost.get())
        };
        let (fragments, lost) = chain(&[]);
        assert!(fragments > 2, "a chain: {fragments}");
        assert_eq!(lost, 0, "CONTROL: nothing lost");
        let last = fragments - 1;
        assert_eq!(chain(&[0]).1, 1, "its first fragment lost");
        assert_eq!(chain(&[1]).1, 1, "a middle fragment lost");
        assert_eq!(chain(&[last]).1, 1, "its last fragment lost");
        assert_eq!(chain(&[0, 1, last]).1, 1, "three of its fragments lost");
        // The next chain starts its count afresh.
        let socket = Socket::with_room(16);
        socket.fail_offers.borrow_mut().push(0);
        let mut place = place(24, false);
        for answered in [PushOutcome::Lost, PushOutcome::Pushed] {
            assert_eq!(
                push(&mut place, &socket, message(true, false), LONG),
                answered
            );
        }
        assert_eq!(socket.lost.get(), 1, "the second chain lost nothing");
    }

    /// A message of a window whose open batch has no room for it goes no further where the link fails
    /// that batch: it is answered lost and is on no wire, so no message told as failed reaches the
    /// peer, and the one after it opens a frame of its own. CONTROL: the same overflow on a link that
    /// takes the batch sends both. Turned red by a message written into a new batch behind the one
    /// its link failed.
    #[test]
    fn a_message_behind_a_batch_its_link_failed_is_written_nowhere() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let overflow = |fails: bool| {
            let socket = Socket::with_room(8);
            if fails {
                socket.fail_offers.borrow_mut().push(0);
            }
            let mut window = place(16, false);
            let mut answers = Vec::new();
            for bytes in [b"first....", b"second...", b"third...."] {
                let answer = ride(&mut window, &socket, message(true, false), bytes, windowed);
                answers.push(answer.expect("a typed outcome"));
            }
            window.flush(&socket, 1_000);
            let seen = socket.seen();
            let reached = |bytes: &[u8]| {
                seen.iter()
                    .any(|datagram| datagram.windows(bytes.len()).any(|at| at == bytes))
            };
            (
                answers,
                [reached(b"first"), reached(b"second"), reached(b"third")],
            )
        };
        use PushOutcome::{Lost, Pushed};
        assert_eq!(
            overflow(false),
            (vec![Pushed, Pushed, Pushed], [true, true, true]),
            "CONTROL: a link that takes each batch"
        );
        assert_eq!(
            overflow(true),
            (vec![Pushed, Lost, Pushed], [false, false, true])
        );
    }

    /// Of the messages lost, those told apart as data a frame had taken: the data messages of a
    /// batch given up and not the control message beside them, and no message dropped before a
    /// frame took it. The CONTROL is the count of them all. Turned red by a control message counted
    /// as data, or a class carried from one batch into the next.
    #[cfg(feature = "link-loss-detail")]
    #[test]
    fn framed_data_lost_of_a_batch_leaves_out_its_control_messages() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let control = PlaceMessage {
            control: true,
            ..message(true, false)
        };
        for (batch, data) in [
            (&[control, message(true, false), message(true, false)], 2),
            (&[message(true, false), control, message(true, false)], 2),
            (&[control, control, control], 0),
        ] {
            let socket = Socket::with_room(8);
            let mut window = place(64, false);
            for message in batch {
                assert_eq!(
                    ride(&mut window, &socket, *message, b"a", windowed),
                    Ok(PushOutcome::Pushed)
                );
            }
            socket.fail.set(true);
            window.flush(&socket, 1_000);
            assert_eq!(socket.lost.get(), 3, "CONTROL: each message of the frame");
            assert_eq!(socket.framed_data_lost.get(), data);
            assert_eq!(
                ride(&mut window, &socket, message(true, false), b"d", ALONE),
                Ok(PushOutcome::Lost),
                "the next message, its link failing still, is answered lost"
            );
            assert_eq!(
                socket.framed_data_lost.get(),
                data + 1,
                "the next batch by its own message"
            );
        }
        let socket = Socket::with_room(8);
        socket.rooms.borrow_mut().push_back(LinkRoom::Congested);
        let mut place = place(64, false);
        assert_eq!(
            push(&mut place, &socket, message(true, true), b"a"),
            PushOutcome::Congested
        );
        assert_eq!(
            (socket.lost.get(), socket.framed_data_lost.get()),
            (0, 0),
            "no frame took it"
        );
    }

    /// A chain cut with some of it gone loses its one message, droppable or blocking, where a chain
    /// a probe cut keeps it for its sender and a control message's chain is no data's; a chain one
    /// of whose fragments was lost loses it once. Turned red by a cut chain left out, counted with
    /// the batches given up, or counted for a message its sender sends again.
    #[cfg(all(feature = "link-loss-detail", feature = "transport-fragmentation"))]
    #[test]
    fn framed_data_lost_of_a_chain_cut_is_its_one_message() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let cut = |message: PlaceMessage, deadline: PushDeadline, rooms: &[LinkRoom]| {
            let socket = Socket::with_room(16);
            socket.rooms.borrow_mut().extend(rooms.iter().copied());
            let mut place = place(24, false);
            let pushed = place.push_riding(
                &socket,
                message,
                WireWriter::new(&body(LONG)),
                ALONE,
                &mut { deadline },
            );
            (pushed, socket.lost.get(), socket.framed_data_lost.get())
        };
        let full = [LinkRoom::Free, LinkRoom::Congested];
        let waits = waits(0);
        let control = PlaceMessage {
            control: true,
            ..message(true, false)
        };
        assert_eq!(
            cut(message(true, false), PushDeadline::new(false, &waits), &[]),
            (Ok(PushOutcome::Pushed), 0, 0),
            "CONTROL: a chain that left whole"
        );
        assert_eq!(
            cut(message(true, true), PushDeadline::new(true, &waits), &full),
            (Ok(PushOutcome::Congested), 0, 1),
            "a droppable chain cut"
        );
        assert_eq!(
            cut(
                message(true, false),
                PushDeadline::new(false, &waits),
                &full
            ),
            (Ok(PushOutcome::ChainExpired), 0, 1),
            "a blocking chain cut"
        );
        assert_eq!(
            cut(control, PushDeadline::new(false, &waits), &full),
            (Ok(PushOutcome::ChainExpired), 0, 0),
            "a control message's"
        );
        #[cfg(feature = "alloc")]
        assert_eq!(
            cut(
                message(true, false),
                PushDeadline::probe(false, &waits),
                &full
            ),
            (Ok(PushOutcome::Congested), 0, 0),
            "a probe's message is its caller's"
        );

        let socket = Socket::with_room(16);
        socket.fail_offers.borrow_mut().push(0);
        let mut place = place(24, false);
        assert_eq!(
            push(&mut place, &socket, message(true, false), LONG),
            PushOutcome::Lost
        );
        assert_eq!(
            (socket.lost.get(), socket.framed_data_lost.get()),
            (1, 1),
            "a chain one of whose fragments was lost"
        );
    }

    /// A batch given up for want of room loses every message its frame held but the one whose
    /// push it answers congested, which is that push's sender's to count as dropped; one its link
    /// failed loses that message too, its push answered lost. The CONTROL is the failed batch.
    /// Turned red by a given-up batch whose answered message the place counts lost as well
    /// (`BatchLoss::answered`), or one whose other messages it leaves out.
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn lost_messages_of_a_batch_given_up_for_room_leave_out_its_answered_one() {
        let windowed = PlaceRide {
            in_window: true,
            ..ALONE
        };
        let express = PlaceMessage {
            express: true,
            ..message(true, true)
        };
        for (fails, answer, lost) in [
            (true, PushOutcome::Lost, 3),
            (false, PushOutcome::Congested, 2),
        ] {
            let socket = Socket::with_room(8);
            let mut window = place(64, false);
            for bytes in [b"a", b"b"] {
                assert_eq!(
                    ride(&mut window, &socket, message(true, true), bytes, windowed),
                    Ok(PushOutcome::Pushed)
                );
            }
            if fails {
                socket.fail.set(true);
            } else {
                socket.room.set(0);
            }
            assert_eq!(
                ride(&mut window, &socket, express, b"c", windowed),
                Ok(answer),
                "the push that sent the batch (failed: {fails})"
            );
            assert_eq!(socket.given_up.get(), 1, "one datagram (failed: {fails})");
            assert_eq!(socket.lost.get(), lost, "failed: {fails}");
            #[cfg(feature = "link-loss-detail")]
            assert_eq!(
                socket.framed_data_lost.get(),
                lost,
                "each of them data (failed: {fails})"
            );
        }
        let socket = Socket::with_room(0);
        let mut place = place(64, false);
        assert_eq!(
            push(&mut place, &socket, message(true, true), b"a"),
            PushOutcome::Congested
        );
        assert_eq!(
            (socket.given_up.get(), socket.lost.get()),
            (1, 0),
            "a frame of its one message"
        );
    }

    /// A chain whose fragment the socket has no room for, on a place that keeps none and with no
    /// wait for it, ends there, nothing after that fragment offered, and its push answers as a
    /// chain cut for want of room does: congested where nothing of it left, or where it is a
    /// droppable message's or a probe's, and expired where a blocking message's chain left in
    /// part. Its message is its sender's drop, which the place counts lost nowhere, and data a
    /// frame took where some of it left and it is not a probe's. The CONTROL is the same chain on
    /// a socket with room. Turned red by a chain written on behind its given-up fragment, one
    /// answered pushed (`PlaceState::chain`), its message counted lost by the place
    /// (`BatchLoss::answered`), or a wait for the socket where the message has none.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_given_up_for_room_ends_there_and_answers_as_cut() {
        const LONG: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
        let at_once = TxQueueConf {
            wait_before_drop_us: 0,
            max_wait_before_drop_fragments_us: 0,
            wait_before_close_us: 0,
            ..waits(0)
        };
        let send = |room: usize, message: PlaceMessage, deadline: PushDeadline| {
            let socket = Socket::with_room(room);
            // A wait would free room, so one made shows as a chain that left.
            socket.frees.set(1);
            let mut place = place(24, false);
            let pushed = place.push_riding(
                &socket,
                message,
                WireWriter::new(&body(LONG)),
                ALONE,
                &mut { deadline },
            );
            assert_eq!(socket.waits.get(), 0, "nothing waited for the socket");
            #[cfg(feature = "link-loss-count")]
            let lost = socket.lost.get();
            #[cfg(not(feature = "link-loss-count"))]
            let lost = 0;
            #[cfg(feature = "link-loss-detail")]
            let framed = socket.framed_data_lost.get();
            #[cfg(not(feature = "link-loss-detail"))]
            let framed = 0;
            (
                pushed,
                socket.seen().len(),
                socket.given_up.get(),
                lost,
                framed,
            )
        };
        let droppable = || PushDeadline::new(true, &at_once);
        let blocking = || PushDeadline::new(false, &at_once);
        let (pushed, fragments, given_up, _, _) = send(16, message(true, true), droppable());
        assert_eq!(
            (pushed, given_up),
            (Ok(PushOutcome::Pushed), 0),
            "CONTROL: a socket with room"
        );
        assert!(fragments > 2, "a chain: {fragments}");
        let part = u32::from(cfg!(feature = "link-loss-detail"));
        assert_eq!(
            send(0, message(true, true), droppable()),
            (Ok(PushOutcome::Congested), 0, 1, 0, 0),
            "a droppable chain given up at its first fragment"
        );
        assert_eq!(
            send(0, message(true, false), blocking()),
            (Ok(PushOutcome::Congested), 0, 1, 0, 0),
            "a blocking chain given up at its first fragment"
        );
        assert_eq!(
            send(1, message(true, true), droppable()),
            (Ok(PushOutcome::Congested), 1, 1, 0, part),
            "a droppable chain given up past its first fragment"
        );
        assert_eq!(
            send(1, message(true, false), blocking()),
            (Ok(PushOutcome::ChainExpired), 1, 1, 0, part),
            "a blocking chain given up past its first fragment"
        );
        #[cfg(feature = "alloc")]
        assert_eq!(
            send(
                1,
                message(true, false),
                PushDeadline::probe(false, &at_once)
            ),
            (Ok(PushOutcome::Congested), 1, 1, 0, 0),
            "a probe's chain, its message its caller's"
        );
    }
}
