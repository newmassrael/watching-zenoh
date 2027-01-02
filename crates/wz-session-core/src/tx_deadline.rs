// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2928 — one message's congestion outcome and deadline, shared by every
//! transport that pushes onto a bounded link queue.
//!
//! The unicast session (`session_actions`) grew these in R2923 / R2926; the
//! multicast transmission pipeline asks the same questions of its queue, and
//! upstream answers both from one `TransmissionPipeline`
//! (`io/zenoh-transport/src/multicast/link.rs` @ `let tpc = TransmissionPipelineConf {`),
//! so the two transports share one deadline rather than two copies of it.

use sce_forge_runtime::codec::CodecError;

#[cfg(feature = "tx-expiry-run")]
use crate::limit_binding::Quota;
use crate::link::RoomWait;
use crate::session_init_params::TxQueueConf;

/// R2923 / R2926 — whether a message was pushed onto its conduit's link, or
/// found no room within its deadline (a congestion drop), or was dropped behind
/// a conduit another sender held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// The message is on the link's queue.
    Pushed,
    /// The link failed a batch this push handed it: the message's own, or one it sent to make
    /// room for the message. What that batch held is lost, its number the next one's. Never a
    /// batch its link had no room to begin and the place keeps, or one whose link took it and
    /// owes part of it: those still leave, and the message is [`Self::Pushed`]. Never one its link
    /// let go for want of room: the message found none either ([`Self::Congested`]). Never through a
    /// wire that tells no loss (`send_place::PlaceWire::TELLS_LOSS`).
    Lost,
    /// No room was found within the message's deadline: answered as sent, or told its sender, as
    /// the queue profile says ([`HeldDrop::tells`](crate::session_init_params::HeldDrop::tells)).
    Congested,
    /// The message may be dropped and another sender held its conduit, so the queue profile
    /// dropped it at once with nothing asked of the link
    /// ([`HeldDrop::DropAtOnce`](crate::session_init_params::HeldDrop::DropAtOnce)): a
    /// congestion drop the sender is told of, as pico's put fails when its held transmit lock
    /// drops the message.
    Held,
    /// The message's body refused it (a key or a payload past its protocol bound), so nothing was
    /// framed or queued: the sender is told, as a session's own send refuses it.
    Refused(CodecError),
    /// A blocking message's chain of fragments found no room for a fragment after its first
    /// within the message's wait, so the rest of it did not leave, its stop fragment told the peer
    /// to let go of what it staged where the build carries one, and its sequence numbers are
    /// spent. Unlike [`Self::Congested`] some of it left, so it is never the caller's to send
    /// again: it is the blocking message's expiry, as upstream's queue gives the message up once
    /// no batch came for a fragment within its deadline
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `// Still no available batch.`) and its
    /// transport answers a blocking message not pushed by closing
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`).
    ChainExpired,
}

/// What a BLOCKING message that found no room in its deadline costs: the one decision the
/// `tx-expiry-keeps-session` policy makes, taken where the unicast sender and the router's
/// egress sweep both give up on a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxExpiry {
    /// Upstream's behaviour: the message is dropped and the session closes as unresponsive
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`),
    /// with the sender told nothing.
    Closing,
    /// The policy: the message is dropped, the sender is told
    /// ([`SendWireError::Expired`](crate::send_wire_error::SendWireError::Expired)), and the
    /// session stays open.
    Kept,
}

impl TxExpiry {
    /// The outcome the build's queue configuration gives an expired blocking message.
    pub const fn of(conf: &TxQueueConf) -> Self {
        if conf.expiry_keeps_session {
            Self::Kept
        } else {
            Self::Closing
        }
    }
}

/// The run of blocking messages that found no room, one after another, on one session: what a
/// circuit breaker counts. `tx-expiry-keeps-session` keeps the session open for each expiry,
/// and `TX_EXPIRY_CLOSE_AFTER` is how long a link may stay blocked before it is not kept any
/// more. A message that finds room is proof the link moves, so it ends the run.
///
/// It counts messages in a row and not messages in a period, so it needs no clock: a session
/// has none fine enough, and a run of expiries is already spread over `wait_before_close` each.
///
/// A plain count, not an atomic: it lives in the session's out-of-band state, under the lock
/// that state already has, where it takes the room of a field's padding and no new bytes.
#[cfg(feature = "tx-expiry-run")]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExpiryRun {
    run: u16,
}

#[cfg(feature = "tx-expiry-run")]
impl ExpiryRun {
    /// A message was pushed, so the link has room: the run ends.
    pub fn pushed(&mut self) {
        self.run = 0;
    }

    /// A blocking message expired. Whether the run it completes is as long as `close_after`
    /// allows, which is the expiry that closes the session; every expiry after it is too, so a
    /// close asked for twice is the same close. With no bound no run closes it.
    pub fn expired(&mut self, close_after: Quota) -> bool {
        if close_after.is_unbounded() {
            return false;
        }
        self.run = self.run.saturating_add(1);
        !close_after.admits(usize::from(self.run).saturating_add(1))
    }
}

/// R2926 — one message's congestion deadline, held across every ask for room
/// its frame or fragment chain makes: upstream's `Deadline` over a
/// `LazyDeadline` over a `WaitTime`
/// (`io/zenoh-transport/src/common/pipeline.rs` @ `fn advance(&mut self, instant: &mut Instant) {`).
///
/// A droppable message starts with `wait_before_drop`, and each fragment it
/// puts on the wire extends the deadline by an increment that DOUBLES, the
/// extensions together capped by `max_wait_before_drop_fragments`. A blocking
/// message has no cap to spend, so upstream's advance leaves its deadline
/// where it is: the whole chain shares one `wait_before_close`.
///
/// The deadline is held as microseconds LEFT, not as an instant: a session
/// has no clock that fine, and each ask reports how long it waited
/// ([`crate::link::RoomAnswer`]), which is what spends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushDeadline {
    /// Microseconds left before the deadline.
    left_us: u64,
    /// Of a droppable message, the increment its last fragment added, which the next doubles. Of a
    /// blocking one, the `tx-no-progress-deadline` policy's window, which it may wait with no
    /// fragment of it going out: a SECOND bound beside `left_us`, never a replacement for it, so
    /// the message is given up on at whichever comes first, and a fragment out restarts only this
    /// window. [`NO_WINDOW`] is upstream's behaviour, the total wait alone.
    step_us: u64,
    /// What is left of `max_wait_before_drop_fragments` for a droppable message, and of the window
    /// since the last fragment went out for a blocking one.
    rest_us: u64,
    /// The sender that comes back for the message where it found no room ([`Self::of_sender`]),
    /// zero for one that does not.
    #[cfg(feature = "tx-kept-chain")]
    sender: u64,
    /// The bits of [`DROPPABLE`] and those beside it that hold of the message, in one store, so a
    /// deadline is made in as many writes as it has words.
    marks: u16,
    /// That the deadline was made, so a message that made none yet ([`LateDeadline`]) is told in no
    /// word beside it: one would lie on the frame of every send.
    made: Made,
}

/// The one value of [`PushDeadline`]'s `made`: what else its byte may hold is what
/// `Option<PushDeadline>` says none by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Made {
    Yes = 1,
}

const _: () = assert!(size_of::<Option<PushDeadline>>() == size_of::<PushDeadline>());

/// The window of a blocking message no window bounds: longer than any wait.
const NO_WINDOW: u64 = u64::MAX;

/// The message may be dropped when its link has no room ([`PushDeadline::droppable`]).
const DROPPABLE: u16 = 1;
/// The sender may not wait at all ([`PushDeadline::probe`]), for every frame and fragment of the
/// message. A configured wait of zero is not the same: it still sends a chain, and abandons it if
/// the lane fills.
const PROBING: u16 = 1 << 1;
/// The sender holds the room of every frame of the message ([`PushDeadline::covered`]), so a chain
/// asks for no room after its first frame either.
const COVERED: u16 = 1 << 2;
/// The message's chain draws on the session's fragment budget ([`TxQueueConf::fragment_credit`]).
#[cfg(feature = "tx-fragment-credit")]
const CREDITS_FRAGMENTS: u16 = 1 << 3;
/// The message's chain goes to its end once begun ([`PushDeadline::to_the_end`]).
#[cfg(wz_chain_to_end)]
const TO_END: u16 = 1 << 4;
/// The sender spent the message's wait before it sent ([`PushDeadline::spent`]).
#[cfg(feature = "alloc")]
const SPENT: u16 = 1 << 5;
/// No chain of the message begins now ([`PushDeadline::holding_chain`]).
#[cfg(wz_chain_hold)]
const HOLDS_CHAIN: u16 = 1 << 6;
/// The message rides a window answered as one ([`PushDeadline::rides_told`]).
#[cfg(wz_told_window)]
const TOLD: u16 = 1 << 7;
/// That window is a turn of one frame ([`PushDeadline::rides_turn`]).
#[cfg(wz_told_window)]
const TURN: u16 = 1 << 9;
/// The sender offers the message again where its link has no room for it, whatever its wait reads
/// ([`PushDeadline::comes_back`]).
#[cfg(feature = "alloc")]
const COMES_BACK: u16 = 1 << 8;

/// The bit of a sender's name ([`PushDeadline::of_sender`]) that says more than one message is sent
/// under it, so the name does not tell which of them a kept chain was cut from and the message's
/// bytes are asked (`send_place`'s `KeptChain`). Without it the name is one message's.
#[cfg(feature = "tx-kept-chain")]
pub const MANY_MESSAGES: u64 = 1 << 62;

/// The name `sender` of messages that are not the one its sender names
/// ([`MANY_MESSAGES`]): the same sender's, and zero, the name of none, for zero.
#[cfg(feature = "tx-kept-chain")]
pub const fn of_many_messages(sender: u64) -> u64 {
    if sender == 0 {
        0
    } else {
        sender | MANY_MESSAGES
    }
}

/// The word a link keeps of its messages' sender (`SessionLinkActions::set_chain_sender`) where it
/// says what a message that may be dropped has left of its one wait, in microseconds
/// (`SessionLinkActions::with_wait_left`), and no name. No name is made of it: every one an engine
/// gives has the word's top bit.
#[cfg(wz_sender_word)]
pub(crate) const fn time_left(left_us: u64) -> u64 {
    if left_us < TIME_LEFT {
        TIME_LEFT | left_us
    } else {
        TIME_LEFT | (TIME_LEFT - 1)
    }
}

/// The mark of [`time_left`], above the longest time it says.
#[cfg(wz_sender_word)]
const TIME_LEFT: u64 = 1 << 61;

/// What `word` says is left ([`time_left`]), `None` where it names a sender or none.
#[cfg(all(wz_sender_word, wz_data_send))]
#[inline(always)]
pub(crate) const fn time_left_of(word: u64) -> Option<u64> {
    if word & !(TIME_LEFT - 1) == TIME_LEFT {
        Some(word & (TIME_LEFT - 1))
    } else {
        None
    }
}

/// What every name of an answer's sends has above its request id ([`answer_sender`]): the marks of a
/// sender of many messages, below the names an engine keeps for the sends its program comes back for.
#[cfg(any(feature = "replay-cache", feature = "tx-kept-chain"))]
const ANSWERS: u32 = u32::MAX - 1;

/// The name of the sends of the answer to the query of `rid` on its link, by whoever makes them where
/// it waits for no room: such an answer makes one reply at a time and comes back with the one it was
/// refused, the same bytes, before it makes another. One that comes back with other bytes left the
/// message its kept chain was cut from, whose refusal it was told (`send_place`'s `KeptChain`).
#[cfg(any(feature = "replay-cache", feature = "tx-kept-chain"))]
pub const fn answer_sender(rid: crate::wire_id::RequestId) -> u64 {
    ((ANSWERS as u64) << 32) | rid as u64
}

/// Whether `sender` names an answer's sends ([`answer_sender`]).
#[cfg(any(feature = "replay-cache", feature = "tx-kept-chain"))]
pub const fn names_an_answer(sender: u64) -> bool {
    sender >> 32 == ANSWERS as u64
}

/// The name the chain of a reply to the query of `rid` is kept under while nobody waits for the room its
/// link refused the reply for, before the program asks for it or once it let go of the reply: no one's,
/// so the next message with room cuts it, and nothing lost, as the program was told of the refusal.
#[cfg(any(feature = "replay-cache", feature = "tx-kept-chain"))]
pub const fn refused_answer(rid: crate::wire_id::RequestId) -> u64 {
    ((ANSWERS - 1) as u64) << 32 | rid as u64
}

/// The name of every send of a session its program drives, just before those of the refused answers
/// ([`refused_answer`]), as a chain kept under it gives way as theirs does: such a send waits for no
/// room, and nothing tells whether the program comes back with the message it was refused.
pub const PROGRAM_SENDER: u64 = 0xffff_fffc_ffff_ffff;

/// Whether no one holds up the others for a chain kept under `sender`: a refused answer's
/// ([`refused_answer`]), or one of a session its program drives ([`PROGRAM_SENDER`]). Its maker may
/// come back with the message and goes on with the chain then, but the next message of any other sender
/// with room cuts it.
#[cfg(any(feature = "replay-cache", feature = "tx-kept-chain"))]
pub const fn waits_for_no_maker(sender: u64) -> bool {
    sender.wrapping_sub(PROGRAM_SENDER) <= 1 << 32
}

#[cfg(any(feature = "replay-cache", feature = "tx-kept-chain"))]
const _: () = {
    assert!(PROGRAM_SENDER + 1 == refused_answer(0));
    assert!(waits_for_no_maker(PROGRAM_SENDER) && waits_for_no_maker(refused_answer(u32::MAX)));
    assert!(!waits_for_no_maker(PROGRAM_SENDER - 1) && !waits_for_no_maker(answer_sender(0)));
};

#[cfg(feature = "tx-kept-chain")]
const _: () = assert!(refused_answer(0) & PROGRAM_SENDER & MANY_MESSAGES != 0);

/// Whether the names `one` and `other` are the same sender's, whichever messages each says it
/// sends ([`MANY_MESSAGES`]).
#[cfg(feature = "tx-kept-chain")]
pub const fn same_sender(one: u64, other: u64) -> bool {
    (one ^ other) & !MANY_MESSAGES == 0
}

impl PushDeadline {
    /// The deadline a message starts with: `wait_before_drop` when it is
    /// droppable, `wait_before_close` when it blocks.
    pub fn new(droppable: bool, conf: &TxQueueConf) -> Self {
        let (left_us, step_us, rest_us) = if droppable {
            (
                conf.wait_before_drop_us,
                conf.wait_before_drop_us,
                conf.max_wait_before_drop_fragments_us,
            )
        } else {
            let window_us = conf.no_progress_us.unwrap_or(NO_WINDOW);
            (conf.wait_before_close_us, window_us, window_us)
        };
        Self {
            left_us,
            step_us,
            rest_us,
            #[cfg(feature = "tx-kept-chain")]
            sender: 0,
            marks: Self::marks_of(droppable, conf),
            made: Made::Yes,
        }
    }

    /// The marks of a message's deadline that its sender states nothing of: whether it may be
    /// dropped, and what its queue says of its chain.
    fn marks_of(droppable: bool, conf: &TxQueueConf) -> u16 {
        let marks = if droppable { DROPPABLE } else { 0 };
        #[cfg(feature = "tx-fragment-credit")]
        let marks = if conf.fragment_credit {
            marks | CREDITS_FRAGMENTS
        } else {
            marks
        };
        #[cfg(not(feature = "tx-fragment-credit"))]
        let _ = conf;
        marks
    }

    /// The deadline of a message its sender waits for nothing for, marked `mark`: no wait is left
    /// and no fragment gives any. No window bounds a blocking one, so a link's own total
    /// ([`Self::left_on_link`]) is read alone. What it holds besides its waits is the queue's
    /// (`conf`), as [`Self::new`]'s.
    #[cfg(feature = "alloc")]
    fn at_once(droppable: bool, conf: &TxQueueConf, mark: u16) -> Self {
        let window_us = if droppable { 0 } else { NO_WINDOW };
        Self {
            left_us: 0,
            step_us: window_us,
            rest_us: window_us,
            #[cfg(feature = "tx-kept-chain")]
            sender: 0,
            marks: Self::marks_of(droppable, conf) | mark,
            made: Made::Yes,
        }
    }

    /// Whether the bit `mark` holds of the message.
    #[inline(always)]
    const fn marked(&self, mark: u16) -> bool {
        self.marks & mark != 0
    }

    /// Whether the message it is the deadline of may be dropped when its link has no room.
    pub fn droppable(&self) -> bool {
        self.marked(DROPPABLE)
    }

    /// This deadline, of a message whose sender `sender` names: a sender that may not wait under
    /// the place it sends from, lets it go to wait for room, and comes back with the same message.
    /// The place keeps for it a blocking chain whose fragment past its first found no room
    /// ([`Self::keeps_chain`]) and goes on with it when that sender comes back, so a chain is
    /// waited for between its fragments as upstream's queue waits for each fragment's batch, with
    /// nothing held. Zero names no sender.
    ///
    /// The name is the message's too: the place reads none of its bytes to know the message its
    /// sender comes back with. One that names more than one message says so ([`MANY_MESSAGES`]).
    #[cfg(feature = "tx-kept-chain")]
    pub fn of_sender(self, sender: u64) -> Self {
        Self { sender, ..self }
    }

    /// The sender that comes back for the message (`Self::of_sender`), zero for none.
    pub fn sender(&self) -> u64 {
        #[cfg(feature = "tx-kept-chain")]
        {
            self.sender
        }
        #[cfg(not(feature = "tx-kept-chain"))]
        {
            0
        }
    }

    /// The deadline of a message sent under promised room whose sender comes back for it
    /// (`Self::of_sender`): [`Self::probe`]'s, the room of every frame held where `covered`, and a
    /// chain of it that finds no room is kept until its sender brought it to its end. No wait of
    /// another sender cuts it, as the links beside it were sent the message on the promise that
    /// this one takes it whole.
    #[cfg(wz_chain_to_end)]
    pub fn to_the_end(droppable: bool, conf: &TxQueueConf, covered: bool) -> Self {
        let probe = Self::probe(droppable, conf);
        let covered = if covered { COVERED } else { 0 };
        Self {
            marks: probe.marks | TO_END | covered,
            ..probe
        }
    }

    /// This deadline, of a message its session holds back where it is past one frame
    /// (`SessionLinkActions::hold_chains`): a chain of it that has not begun is answered as one
    /// whose first fragment found no room.
    #[cfg(wz_chain_hold)]
    pub fn holding_chain(self) -> Self {
        Self {
            marks: self.marks | HOLDS_CHAIN,
            ..self
        }
    }

    /// Whether no chain of the message begins now ([`Self::holding_chain`]).
    #[cfg(wz_chain_hold)]
    pub fn holds_chain(&self) -> bool {
        self.marked(HOLDS_CHAIN)
    }

    /// The message rides a window whose messages are all of its sender, who says them again where one
    /// of their batches finds no room (`SessionLinkActions::begin_told_window`), a `turn` of one frame
    /// (`SessionLinkActions::begin_told_turn`) or not.
    #[cfg(wz_told_window)]
    pub(crate) fn rides_told(&mut self, turn: bool) {
        self.marks |= if turn { TOLD | TURN } else { TOLD };
    }

    /// Whether the message goes in the frame open ahead of it or not at all ([`Self::rides_told`]).
    #[cfg(wz_told_window)]
    pub(crate) fn rides_turn(&self) -> bool {
        self.marked(TURN)
    }

    /// Whether it does ([`Self::rides_told`]).
    #[cfg(wz_told_window)]
    pub(crate) fn is_told(&self) -> bool {
        self.marked(TOLD)
    }

    /// Whether a chain of the message goes to its end once begun ([`Self::to_the_end`]).
    #[cfg(wz_chain_to_end)]
    pub fn goes_to_end(&self) -> bool {
        self.marked(TO_END)
    }

    /// Whether a chain of the message whose fragment past its first finds no room is kept for its
    /// sender rather than cut: a message of a sender that may not wait now (`Self::probe`) and
    /// comes back for it (`Self::of_sender`), droppable or not. Upstream's queue waits for
    /// each fragment's batch within the message's deadline whichever its congestion control
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `// adopt deadline for the next fragment`),
    /// and zenoh-pico writes the whole chain under its transmit lock, blocking on the socket
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_Z_RETURN_IF_ERR(_z_link_send_wbuf(`):
    /// neither cuts a chain the moment its link is full. The sender's wait for room is its
    /// message's ([`Self::drop_wait_us`] for a droppable one), and the chain is cut once that
    /// is spent (`Self::spent`).
    pub fn keeps_chain(&self) -> bool {
        self.sender() != 0 && self.is_probe()
    }

    /// How long a droppable message waits for its link's room in all once `sent` fragments of
    /// it went out: `wait_before_drop`, extended for each fragment by an increment that doubles,
    /// the extensions together bounded by `max_wait_before_drop_fragments`, as
    /// [`Self::next_fragment`] extends a deadline that waits itself. What a sender that waits
    /// with nothing held bounds the message's wait by.
    pub fn drop_wait_us(conf: &TxQueueConf, sent: usize) -> u64 {
        let mut deadline = Self::new(true, conf);
        deadline.fragments_out(sent);
        deadline.left_us
    }

    /// `fragments` fragments of the message went out: [`Self::next_fragment`] for each, which a
    /// sender that waits with nothing held counts after it comes back for its kept chain. Past a
    /// droppable message's cap a fragment extends nothing, and a blocking message's window is
    /// whole again after the first, so the walk ends there.
    pub fn fragments_out(&mut self, fragments: usize) {
        for _ in 0..fragments {
            if self.droppable() && self.rest_us == 0 {
                break;
            }
            self.next_fragment();
            if !self.droppable() {
                break;
            }
        }
    }

    /// Whether this deadline belongs to a sender that may not wait (`Self::probe`, which a build
    /// without its heap does not have: there every sender waits).
    pub fn is_probe(&self) -> bool {
        self.marked(PROBING)
    }

    /// The deadline of a message whose sender reserved the room of every frame it leaves in
    /// before sending any: [`Self::new`]'s, except that a fragment chain asks for no room after
    /// its first frame, since that room is the sender's already and asking would count the
    /// sender's own promise against the lane.
    pub fn covered(droppable: bool, conf: &TxQueueConf) -> Self {
        let ordinary = Self::new(droppable, conf);
        Self {
            marks: ordinary.marks | COVERED,
            ..ordinary
        }
    }

    /// Whether every frame's room was reserved before the send ([`Self::covered`]).
    pub fn is_covered(&self) -> bool {
        self.marked(COVERED)
    }

    /// The deadline of a sender that may not wait at all: every ask for room is made with a
    /// wait of zero, and no fragment extends it. A router forwarding to many faces uses it so
    /// that one face with a full queue costs the loop an answer and not a stall; the message
    /// that found no room is the caller's to keep and send again.
    ///
    /// A message that is a chain of fragments longer than the queue can hold is not sent at all:
    /// a chain cannot be abandoned and begun again without end, which is what a sender that does
    /// not wait would do to it, so the sender is told to send it waiting. A chain the queue can
    /// hold whole is asked for like any frame, and so is any chain of a blocking message whose
    /// sender comes back for it ([`Self::keeps_chain`]), which is kept, not abandoned.
    ///
    /// Every fragment of a chain it began asks with no wait too: a wait there would be made under
    /// the place, which its sender may not do, and a link asked under the session's lock answers
    /// at once whatever the wait. A chain cut past its first fragment ends with its stop
    /// fragment where the build carries one, and is not the message's expiry, its wait not being
    /// spent: the message is its caller's, which waits for room as its own owner does (a
    /// router's held message, closed past `wait_before_close`) or comes back for the kept chain.
    ///
    /// What the deadline holds besides its waits is the queue's (`conf`), as [`Self::new`]'s.
    #[cfg(feature = "alloc")]
    pub fn probe(droppable: bool, conf: &TxQueueConf) -> Self {
        Self::at_once(droppable, conf, PROBING)
    }

    /// Whether the message's chain draws on the session's fragment budget: the
    /// `tx-fragment-credit` policy of its queue ([`TxQueueConf::fragment_credit`]).
    #[cfg(feature = "tx-fragment-credit")]
    pub fn credits_fragments(&self) -> bool {
        self.marked(CREDITS_FRAGMENTS)
    }

    /// The deadline of a sender that spent the message's wait before it sent, with nothing of the
    /// session held: every ask for room is made with a wait of zero, and one that finds none is
    /// the message's congestion past its wait, a drop or a blocking message's expiry, as an
    /// ordinary deadline's is once spent. Unlike [`Self::probe`] it sends a chain of fragments.
    /// What the deadline holds besides its waits is the queue's (`conf`), as [`Self::new`]'s.
    #[cfg(feature = "alloc")]
    pub fn spent(droppable: bool, conf: &TxQueueConf) -> Self {
        Self::at_once(droppable, conf, SPENT)
    }

    /// This deadline, of a sender that offers the message again where its link has no room for it, and
    /// so has not waited for it to its end: [`Self::spent`]'s with no wait of its own, and what it
    /// finds in front of the message is not its to give up ([`Self::gives_up_batch`]).
    #[cfg(feature = "alloc")]
    #[must_use]
    pub fn comes_back(self) -> Self {
        Self {
            marks: self.marks | COMES_BACK,
            ..self
        }
    }

    /// Whether a push at this deadline, once it waited as long as it may where its wire waits in the
    /// push (`waits`), gives up the batch in front of its message, whose messages were answered as
    /// sent: not a sender that comes back, and one that waits with nothing held only once that wait is
    /// spent. A message that may be dropped waits no longer than that, so it gives up none that holds one
    /// that may not (`blocks`): it goes itself, and the batch at a send of its own class or at a flush.
    // Asked by a send place alone, so compiled where `send_place` is.
    #[cfg(all(
        feature = "transport-batching",
        wz_data_send,
        any(feature = "session-multicast", feature = "session-unicast"),
        feature = "storage-profile"
    ))]
    pub(crate) fn gives_up_batch(&self, waits: bool, blocks: bool) -> bool {
        #[cfg(feature = "alloc")]
        let (spent, back) = (self.marked(SPENT), self.marked(COMES_BACK));
        #[cfg(not(feature = "alloc"))]
        let (spent, back) = (false, false);
        !(self.is_probe() || back) && (waits || spent) && !(blocks && self.droppable())
    }

    /// Whether this is the deadline of a blocking message whose sender spent its whole wait before
    /// it sent (`Self::spent`): one that waited at least as long as a chain kept for another
    /// sender of the place may wait ([`Self::keeps_chain`]) once it met that chain.
    pub fn waited_out(&self) -> bool {
        #[cfg(feature = "alloc")]
        {
            self.marked(SPENT) && !self.droppable()
        }
        #[cfg(not(feature = "alloc"))]
        {
            false
        }
    }

    /// How long the next ask may wait: what is left of the total wait, and, under the
    /// `tx-no-progress-deadline` policy, no more than what is left of the window.
    fn wait_us(&self) -> u64 {
        if self.droppable() {
            self.left_us
        } else {
            self.left_us.min(self.rest_us)
        }
    }

    /// Something of the message went out: under the `tx-no-progress-deadline` policy a blocking
    /// message's window is whole again, its total wait not, and a droppable message, which has no
    /// window, is not moved. What a sender that sends the message over several faces reads of any
    /// face, beside the fragments [`Self::fragments_out`] counts of one chain.
    pub fn progressed(&mut self) {
        if !self.droppable() {
            self.rest_us = self.step_us;
        }
    }

    /// This deadline with its whole wait no longer than `bound_us`, what the fragments of a droppable
    /// message add to it with it: a message waits no longer than what the lease of its link leaves
    /// the link's KeepAlive (`SessionLinkActions::lease_left_us`), whether it may be dropped or not.
    /// What they add is bounded only where `fragments_add` anything: those of a send that ends in its
    /// call add nothing. The bound is read only where the deadline has a wait left
    /// to bound: a probe's or a spent send's waits for nothing, and its sender reads no lease.
    #[must_use]
    pub fn within(mut self, fragments_add: bool, bound_us: impl FnOnce() -> u64) -> Self {
        if self.left_us != 0 {
            let bound_us = bound_us();
            self.left_us = self.left_us.min(bound_us);
            if fragments_add && self.droppable() {
                self.rest_us = self.rest_us.min(bound_us.saturating_sub(self.left_us));
            }
        }
        self
    }

    /// This deadline with no more than `left_us` of its whole wait, what its sender has left of it
    /// (`SessionLinkActions::with_wait_left`).
    #[cfg(all(wz_sender_word, wz_data_send))]
    #[must_use]
    pub(crate) fn of_what_is_left(self, left_us: u64) -> Self {
        Self {
            left_us: self.left_us.min(left_us),
            ..self
        }
    }

    /// How long the message may still wait for room: what is left of its total wait, and, under
    /// the `tx-no-progress-deadline` policy, no more than what is left of its window. Zero once
    /// either is spent.
    pub fn left_us(&self) -> u64 {
        self.wait_us()
    }

    /// [`Self::left_us`] on a link that states its own waits: `total`, the whole wait in place of
    /// the session's with what of it went by, and `window`, the window with no progress in place
    /// of the session's with what went by since something of the message last went out. Either
    /// `None` is the session's. A droppable message waits no longer than `total`, and no longer
    /// than its own wait where the link's is the longer; it has no window, whatever its link states.
    pub fn left_on_link(&self, total: Option<(u64, u64)>, window: Option<(u64, u64)>) -> u64 {
        let mut on = *self;
        if let Some((total_us, spent_us)) = total {
            let left_us = total_us.saturating_sub(spent_us);
            on.left_us = if self.droppable() {
                self.left_us.min(left_us)
            } else {
                left_us
            };
        }
        if let Some((window_us, still_us)) = window.filter(|_| !self.droppable()) {
            on.step_us = window_us;
            on.rest_us = window_us.saturating_sub(still_us);
        }
        on.wait_us()
    }

    /// The ask for room this deadline makes now.
    pub fn ask(&self) -> RoomWait {
        let wait_us = self.wait_us();
        if self.droppable() {
            RoomWait::Drop { wait_us }
        } else {
            RoomWait::Block { wait_us }
        }
    }

    /// Spend what an ask waited, against the total wait and against the window.
    pub fn spend(&mut self, waited_us: u64) {
        self.left_us = self.left_us.saturating_sub(waited_us);
        if !self.droppable() {
            self.rest_us = self.rest_us.saturating_sub(waited_us);
        }
    }

    /// A fragment went out: upstream's `on_next_fragment`, which doubles the
    /// increment and adds it, bounded by what is left of the cap.
    ///
    /// A blocking message has no cap to spend, so upstream leaves its deadline where it is. Under
    /// the `tx-no-progress-deadline` policy a fragment out is progress, and starts the window
    /// again; the total wait is not touched, so the message is still bounded by it. A probe stays
    /// one to the end of its chain (`Self::probe`).
    pub fn next_fragment(&mut self) {
        if !self.droppable() {
            self.progressed();
            return;
        }
        self.step_us = self.step_us.saturating_mul(2);
        let add = self.step_us.min(self.rest_us);
        // `add` is at most what is left.
        self.rest_us = self.rest_us.saturating_sub(add);
        self.left_us = self.left_us.saturating_add(add);
    }
}

/// The deadline a push is handed: made already, or made where it is first asked. A message that
/// joins the frame open for it waits for nothing, so a push that ends there asks for none.
pub trait SenderDeadline {
    /// Whether the message may be dropped when its link has no room
    /// ([`PushDeadline::droppable`]), which is asked of every message.
    fn droppable(&self) -> bool;

    /// The deadline, which the waits of the push spend where it lies.
    fn made(&mut self) -> &mut PushDeadline;
}

impl SenderDeadline for PushDeadline {
    #[inline(always)]
    fn droppable(&self) -> bool {
        Self::droppable(self)
    }

    #[inline(always)]
    fn made(&mut self) -> &mut PushDeadline {
        self
    }
}

/// The deadline of a message whose sender reads it off its session, the lease of the link among
/// it, once and only where the push has something to wait for ([`SenderDeadline`]).
///
/// It lies in its sender's frame (`made`) and not in this, so a push that hands it to its link
/// lends out that alone, and what `make` reads stays in registers.
#[derive(Debug)]
pub struct LateDeadline<'d, F> {
    droppable: bool,
    make: F,
    made: &'d mut Option<PushDeadline>,
}

impl<'d, F: Fn() -> PushDeadline> LateDeadline<'d, F> {
    /// The deadline `make` makes in `made`, of a message that may be dropped where `droppable`.
    #[inline(always)]
    pub const fn new(droppable: bool, make: F, made: &'d mut Option<PushDeadline>) -> Self {
        Self {
            droppable,
            make,
            made,
        }
    }
}

impl<F: Fn() -> PushDeadline> SenderDeadline for LateDeadline<'_, F> {
    #[inline(always)]
    fn droppable(&self) -> bool {
        self.droppable
    }

    #[inline(always)]
    fn made(&mut self) -> &mut PushDeadline {
        self.made.get_or_insert_with(&self.make)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_init_params::WAIT_BEFORE_CLOSE_US;

    /// A deadline made late is made once, at the first ask, and keeps what a wait spends of it;
    /// whether its message may be dropped is told with none made. Turned red by a
    /// `LateDeadline::made` that makes another at each ask, or a `new` that makes one.
    #[test]
    fn a_late_deadline_is_made_once_where_it_is_first_asked() {
        let conf = blocking_conf(None);
        let makes = core::cell::Cell::new(0);
        let mut made = None;
        let make = || {
            makes.set(makes.get() + 1);
            PushDeadline::new(true, &conf)
        };
        let mut late = LateDeadline::new(true, make, &mut made);
        assert!(late.droppable());
        assert_eq!(makes.get(), 0, "nothing asked it");
        let whole = late.made().left_us();
        assert!(whole > 1, "CONTROL: a wait to spend");
        late.made().spend(1);
        assert_eq!(late.made().left_us(), whole - 1);
        assert_eq!(makes.get(), 1);
    }

    /// A name of many messages is its sender's still and says so, and the name of no sender stays
    /// that of none; another sender's is not the same whatever it says. Turned red by a mark set on
    /// zero, which has a chain kept for a sender that never comes back, or one the comparison reads.
    #[cfg(feature = "tx-kept-chain")]
    #[test]
    fn a_name_of_many_messages_is_its_senders() {
        let many = of_many_messages(7);
        assert_ne!(many, 7);
        assert_ne!(many & MANY_MESSAGES, 0);
        assert_eq!(of_many_messages(many), many);
        assert_eq!(of_many_messages(0), 0);
        assert!(same_sender(7, many) && same_sender(many, 7));
        assert!(!same_sender(8, many));
    }

    /// A chain is kept for a probe that names its sender, blocking or droppable, and stays one
    /// past each fragment, so each next fragment asks for room without a wait; a probe that names
    /// none stays one too, and keeps no chain. Only a blocking spent deadline has waited out a
    /// kept chain. Red if `keeps_chain` drops its sender test or takes a droppable message's
    /// chain for one to cut, or if `next_fragment` ends the probe of a keeper.
    #[cfg(feature = "tx-kept-chain")]
    #[test]
    fn only_a_probe_of_a_named_sender_keeps_its_chain() {
        let conf = blocking_conf(None);
        let keeper = PushDeadline::probe(false, &conf).of_sender(7);
        assert!(keeper.keeps_chain());
        assert_eq!(keeper.sender(), 7);
        assert!(
            !PushDeadline::probe(false, &conf).keeps_chain(),
            "no sender"
        );
        assert!(
            PushDeadline::probe(true, &conf).of_sender(7).keeps_chain(),
            "droppable, as upstream's queue waits for each fragment of either"
        );
        assert!(
            !PushDeadline::probe(true, &conf).keeps_chain(),
            "droppable with no sender"
        );
        assert!(
            !PushDeadline::spent(true, &conf).of_sender(7).keeps_chain(),
            "droppable and spent"
        );
        assert!(
            !PushDeadline::spent(false, &conf).of_sender(7).keeps_chain(),
            "spent"
        );
        assert!(
            !PushDeadline::new(false, &conf).of_sender(7).keeps_chain(),
            "waits"
        );

        let mut keeper = keeper;
        keeper.next_fragment();
        assert!(
            keeper.keeps_chain(),
            "a keeper stays one past its first fragment"
        );
        assert_eq!(keeper.ask(), RoomWait::Block { wait_us: 0 });
        let mut unnamed = PushDeadline::probe(false, &conf);
        unnamed.next_fragment();
        assert!(unnamed.is_probe() && !unnamed.keeps_chain());
        assert_eq!(unnamed.ask(), RoomWait::Block { wait_us: 0 });

        assert!(PushDeadline::spent(false, &conf).waited_out());
        assert!(!PushDeadline::spent(true, &conf).waited_out(), "droppable");
        assert!(!PushDeadline::probe(false, &conf).waited_out(), "probe");
        assert!(!PushDeadline::new(false, &conf).waited_out(), "waits");
    }

    /// A droppable message's whole wait once `sent` fragments went out is `wait_before_drop`
    /// plus an increment per fragment that doubles from it, the increments together capped by
    /// `max_wait_before_drop_fragments`, as upstream's `on_next_fragment` extends it: 100, then
    /// 100 + 200, then 100 + 200 + 400, then the cap of 1000 reached at 100 + 1000 and held. A
    /// cap of zero, the zenoh-pico preset's, leaves the wait where it began. Red if the walk
    /// adds a flat step, ignores the cap, or counts a fragment past the cap.
    #[test]
    fn a_droppable_wait_grows_with_its_fragments_up_to_the_cap() {
        let conf = |cap_us: u64| TxQueueConf {
            wait_before_drop_us: 100,
            max_wait_before_drop_fragments_us: cap_us,
            ..TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            )
        };
        let capped = conf(1_000);
        let walked: [u64; 6] =
            core::array::from_fn(|sent| PushDeadline::drop_wait_us(&capped, sent));
        assert_eq!(walked, [100, 300, 700, 1_100, 1_100, 1_100]);
        let none = conf(0);
        assert_eq!(PushDeadline::drop_wait_us(&none, 0), 100);
        assert_eq!(
            PushDeadline::drop_wait_us(&none, 9),
            100,
            "no extension where the cap is zero"
        );
        assert_eq!(
            PushDeadline::drop_wait_us(&capped, usize::MAX),
            1_100,
            "a walk past the cap ends there"
        );
    }

    /// Fragments counted out together move a deadline as each fragment's own `next_fragment`
    /// does: a blocking message's window is whole again, its total wait not given back, and none
    /// counted moves nothing; a droppable message's wait grows as `drop_wait_us` walks it. Red
    /// if a count of zero restarts the window, if the window does not restart, or if the walk
    /// counts a blocking message's fragments against its total.
    #[test]
    fn fragments_counted_out_move_a_deadline_as_each_fragment_does() {
        let mut block = PushDeadline::new(false, &blocking_conf(Some(400)));
        assert_eq!(block.left_us(), 400, "the window bounds the first wait");
        block.spend(300);
        block.fragments_out(0);
        assert_eq!(block.left_us(), 100, "no fragment out gives nothing back");
        block.fragments_out(3);
        assert_eq!(block.left_us(), 400, "the window is whole again");
        block.spend(400);
        block.fragments_out(5);
        assert_eq!(
            block.left_us(),
            300,
            "the total, 700 of it spent, bounds it"
        );
        block.spend(300);
        block.fragments_out(1);
        assert_eq!(block.left_us(), 0, "progress buys no total wait");

        let mut alone = PushDeadline::new(false, &blocking_conf(None));
        alone.spend(250);
        alone.fragments_out(2);
        assert_eq!(
            alone.left_us(),
            750,
            "without the window a fragment moves nothing"
        );

        let conf = TxQueueConf {
            wait_before_drop_us: 100,
            max_wait_before_drop_fragments_us: 1_000,
            ..TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            )
        };
        let mut drop = PushDeadline::new(true, &conf);
        drop.fragments_out(2);
        assert_eq!(drop.left_us(), 700, "100 + 200 + 400");
        drop.fragments_out(9);
        assert_eq!(drop.left_us(), 1_100, "the cap reached and held");
    }

    /// What a droppable message waited is taken off its wait alone: the increments its fragments add
    /// are the cap's, whole however long an ask waited before them. Turned red by a wait counted
    /// against what is left of `max_wait_before_drop_fragments`.
    #[test]
    fn a_wait_takes_nothing_off_what_a_droppable_messages_fragments_add() {
        let conf = TxQueueConf {
            wait_before_drop_us: 100,
            max_wait_before_drop_fragments_us: 1_000,
            ..TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            )
        };
        let mut drop = PushDeadline::new(true, &conf);
        drop.spend(100);
        assert_eq!(drop.left_us(), 0, "the wait is spent");
        drop.fragments_out(9);
        assert_eq!(drop.left_us(), 1_000, "and the whole cap is still added");
    }

    /// Something of the message going out makes a blocking message's window whole again and
    /// gives none of its total back, and moves no droppable message. Red if `progressed`
    /// touches the total wait, or extends a droppable wait.
    #[test]
    fn progress_restarts_only_a_blocking_window() {
        let mut block = PushDeadline::new(false, &blocking_conf(Some(400)));
        block.spend(300);
        block.progressed();
        assert_eq!(block.left_us(), 400);
        block.spend(400);
        block.progressed();
        assert_eq!(
            block.left_us(),
            300,
            "the total, 700 of it spent, bounds it"
        );
        let mut drop = PushDeadline::new(true, &blocking_conf(Some(400)));
        let before = drop;
        drop.progressed();
        assert_eq!(drop, before);
    }

    /// A covered deadline is the ordinary one of the same message apart from the mark, which
    /// neither the ordinary nor the probing deadline carries.
    #[test]
    fn a_covered_deadline_is_the_ordinary_one_marked() {
        let conf = TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        for droppable in [true, false] {
            let covered = PushDeadline::covered(droppable, &conf);
            let ordinary = PushDeadline::new(droppable, &conf);
            assert!(covered.is_covered());
            assert!(!ordinary.is_covered());
            #[cfg(feature = "alloc")]
            assert!(!PushDeadline::probe(droppable, &conf).is_covered());
            assert!(!covered.is_probe());
            assert_eq!(covered.ask(), ordinary.ask(), "droppable {droppable}");
        }
    }

    /// With no count stated, a blocked link is kept however long it stays blocked: the
    /// policy as it was before the limit.
    #[cfg(feature = "tx-expiry-run")]
    #[test]
    fn a_run_of_expiries_never_closes_when_no_count_is_stated() {
        let mut run = ExpiryRun::default();
        for _ in 0..10_000 {
            assert!(!run.expired(Quota::UNBOUNDED));
        }
    }

    /// The count-th expiry in a row is the one that closes the session, and the ones before
    /// it are kept.
    #[cfg(feature = "tx-expiry-run")]
    #[test]
    fn the_expiry_that_completes_the_run_closes_the_session() {
        let three = Quota::at_most(3);
        let mut run = ExpiryRun::default();
        assert!(!run.expired(three));
        assert!(!run.expired(three));
        assert!(run.expired(three));
        // A close asked for again is the same close.
        assert!(run.expired(three));
    }

    /// A count of one is upstream's own answer, the first expiry closes it.
    #[cfg(feature = "tx-expiry-run")]
    #[test]
    fn a_count_of_one_closes_at_the_first_expiry() {
        assert!(ExpiryRun::default().expired(Quota::at_most(1)));
    }

    /// A message that finds room ends the run: the expiries on either side of it are two runs
    /// of two, not one of four, so a link that blocks now and then is never closed.
    #[cfg(feature = "tx-expiry-run")]
    #[test]
    fn a_push_between_expiries_starts_the_count_again() {
        let three = Quota::at_most(3);
        let mut run = ExpiryRun::default();
        assert!(!run.expired(three));
        assert!(!run.expired(three));
        run.pushed();
        assert!(!run.expired(three));
        assert!(!run.expired(three));
        assert!(run.expired(three));
    }

    /// A push with no run open changes nothing.
    #[cfg(feature = "tx-expiry-run")]
    #[test]
    fn a_push_with_no_run_open_leaves_the_count_at_zero() {
        let mut run = ExpiryRun::default();
        run.pushed();
        assert!(!run.expired(Quota::at_most(2)));
        assert!(run.expired(Quota::at_most(2)));
    }

    /// Under pico's transmit model a droppable message asks for room as long
    /// as a blocking one does, and its fragments add nothing past that: pico
    /// drops only on a contended TX mutex, never for a full socket.
    #[test]
    fn a_pico_droppable_message_waits_as_long_as_a_blocking_one() {
        let pico = TxQueueConf::pico_of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        let mut drop = PushDeadline::new(true, &pico);
        let block = PushDeadline::new(false, &pico);
        assert_eq!(
            drop.ask(),
            RoomWait::Drop {
                wait_us: WAIT_BEFORE_CLOSE_US
            }
        );
        assert_eq!(
            block.ask(),
            RoomWait::Block {
                wait_us: WAIT_BEFORE_CLOSE_US
            }
        );
        drop.next_fragment();
        assert_eq!(
            drop.ask(),
            RoomWait::Drop {
                wait_us: WAIT_BEFORE_CLOSE_US
            },
            "a fragment must not stretch a pico drop past the close deadline"
        );
    }

    /// A blocking message's conf: a total wait of 1000 and, optionally, a no-progress window.
    fn blocking_conf(no_progress_us: Option<u64>) -> TxQueueConf {
        TxQueueConf {
            wait_before_close_us: 1_000,
            no_progress_us,
            ..TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            )
        }
    }

    /// A droppable message waits no longer than its bound in all, whatever of its fragments leave: a
    /// bound under its first wait takes the whole of it, one between the two takes the rest off
    /// what its fragments may add, and one past both takes nothing. A blocking message's window is
    /// left as it is. Turned red by a bound that a fragment out takes the message past, or by one
    /// that shortens the window.
    #[test]
    fn a_bound_holds_a_droppable_message_whatever_its_fragments_add() {
        let conf = TxQueueConf {
            wait_before_drop_us: 100,
            max_wait_before_drop_fragments_us: 1_000,
            ..blocking_conf(Some(500))
        };
        for (bound_us, first_us, whole_us) in [(40, 40, 40), (300, 100, 300), (5_000, 100, 1_100)] {
            let mut drop = PushDeadline::new(true, &conf).within(true, || bound_us);
            assert_eq!(drop.left_us(), first_us, "a bound of {bound_us} us");
            drop.fragments_out(9);
            assert_eq!(drop.left_us(), whole_us, "a bound of {bound_us} us");
        }
        let mut block = PushDeadline::new(false, &conf).within(true, || 700);
        block.spend(500);
        block.fragments_out(1);
        assert_eq!(
            block.left_us(),
            200,
            "the total wait, inside a whole window"
        );
    }

    /// A deadline's wait is bounded by what its bound reads, which is read only where there is a
    /// wait to bound: an ordinary blocking deadline reads it once and waits no longer, a probe's
    /// and a spent send's, which wait for nothing, never read it. Turned red by a bound read
    /// whatever the deadline waits, or by one not applied to a deadline that waits.
    #[test]
    fn a_deadline_reads_its_bound_only_where_it_waits() {
        let conf = blocking_conf(None);
        let reads = core::cell::Cell::new(0_usize);
        let bound = |us: u64| {
            let reads = &reads;
            move || {
                reads.set(reads.get() + 1);
                us
            }
        };
        let waits = PushDeadline::new(false, &conf).within(true, bound(400));
        assert_eq!(waits.ask(), RoomWait::Block { wait_us: 400 });
        let longer = PushDeadline::new(false, &conf).within(true, bound(5_000));
        assert_eq!(longer.ask(), RoomWait::Block { wait_us: 1_000 });
        assert_eq!(
            reads.get(),
            2,
            "CONTROL: a deadline that waits reads its bound"
        );
        #[cfg(feature = "alloc")]
        {
            let probe = PushDeadline::probe(false, &conf).within(true, bound(400));
            assert_eq!(probe.ask(), RoomWait::Block { wait_us: 0 });
            let spent = PushDeadline::spent(false, &conf).within(true, bound(400));
            assert_eq!(spent.ask(), RoomWait::Block { wait_us: 0 });
            assert_eq!(
                reads.get(),
                2,
                "a deadline that waits for nothing reads no bound"
            );
        }
    }

    /// Upstream's behaviour, the default of the policy: the total wait alone, which each ask
    /// spends and a fragment out does not give back.
    #[test]
    fn a_blocking_message_has_only_its_total_wait_when_the_policy_is_off() {
        let mut block = PushDeadline::new(false, &blocking_conf(None));
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 1_000 });
        block.spend(750);
        block.next_fragment();
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 250 });
    }

    /// The policy adds a second bound: an ask may wait no longer than the window, though the
    /// total has more left.
    #[test]
    fn with_the_policy_on_an_ask_waits_no_longer_than_the_window() {
        let block = PushDeadline::new(false, &blocking_conf(Some(100)));
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 100 });
    }

    /// A link that waits its own total waits it and not the conf's, what went by taken off, within
    /// the message's window all the same; a link that states its own window waits within it in
    /// place of the conf's, counted from the last progress, and a droppable message has none.
    /// Turned red by a total read off the conf, a link's own that the window does not bound, or a
    /// link's window read over the conf's on a droppable message.
    #[test]
    fn a_links_own_total_replaces_the_confs_within_the_window() {
        let mut block = PushDeadline::new(false, &blocking_conf(None));
        block.spend(300);
        assert_eq!(
            block.left_on_link(Some((400, 300)), None),
            100,
            "shorter than the conf's"
        );
        assert_eq!(
            block.left_on_link(Some((3_000, 300)), None),
            2_700,
            "longer than the conf's"
        );
        assert_eq!(block.left_on_link(Some((200, 300)), None), 0, "spent");
        assert_eq!(block.left_us(), 700, "CONTROL: the conf's own");
        let windowed = PushDeadline::new(false, &blocking_conf(Some(100)));
        assert_eq!(
            windowed.left_on_link(Some((3_000, 0)), None),
            100,
            "the window ends it first"
        );
        assert_eq!(
            block.left_on_link(None, Some((250, 200))),
            50,
            "a link's own window where the session has none"
        );
        assert_eq!(
            windowed.left_on_link(Some((3_000, 0)), Some((900, 100))),
            800,
            "the link's window in place of the session's"
        );
        assert_eq!(
            windowed.left_on_link(None, None),
            windowed.left_us(),
            "CONTROL: the session's"
        );
        let drop = PushDeadline::new(true, &blocking_conf(Some(100)));
        assert_eq!(drop.left_on_link(None, Some((10, 0))), drop.left_us());
    }

    /// A droppable message on a link that states its own total waits no longer than that total,
    /// what went by taken off, and none longer than its own wait: the link's bounds it and does not
    /// replace it. Turned red by a link's total read of a blocking message alone, or one that gives
    /// a droppable message a wait its queue does not.
    #[test]
    fn a_links_own_total_bounds_a_droppable_message() {
        let drop = PushDeadline::new(true, &blocking_conf(None));
        let own = drop.left_us();
        assert!(own > 2, "CONTROL: a wait to bound");
        assert_eq!(drop.left_on_link(Some((own - 1, 1)), None), own - 2);
        assert_eq!(drop.left_on_link(Some((own - 1, own)), None), 0, "spent");
        assert_eq!(drop.left_on_link(Some((own * 3, 0)), None), own);
    }

    /// With no progress the window runs out first and the message is given up on, with most of
    /// the total wait unspent: the point of the policy.
    #[test]
    fn with_the_policy_on_a_stall_ends_the_message_before_the_total_wait() {
        let mut block = PushDeadline::new(false, &blocking_conf(Some(100)));
        block.spend(100);
        assert_eq!(
            block.ask(),
            RoomWait::Block { wait_us: 0 },
            "the window is spent, and 900 of the total is still left"
        );
    }

    /// A fragment out is progress: it starts the window again. It does NOT make the total wait
    /// longer, which is the difference from a renewal of the deadline.
    #[test]
    fn a_fragment_out_restarts_the_window_and_never_the_total_wait() {
        let mut block = PushDeadline::new(false, &blocking_conf(Some(400)));
        block.spend(300);
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 100 });
        block.next_fragment();
        assert_eq!(
            block.ask(),
            RoomWait::Block { wait_us: 400 },
            "the window is whole again"
        );
        block.spend(400);
        block.next_fragment();
        assert_eq!(
            block.ask(),
            RoomWait::Block { wait_us: 300 },
            "700 of 1000 is spent, so the total, not the window, bounds this ask"
        );
        block.spend(300);
        block.next_fragment();
        assert_eq!(
            block.ask(),
            RoomWait::Block { wait_us: 0 },
            "progress cannot buy a total wait that is spent"
        );
    }

    /// A window as long as the total, or longer, adds no bound: the total is always first.
    #[test]
    fn a_window_past_the_total_wait_changes_nothing() {
        let mut block = PushDeadline::new(false, &blocking_conf(Some(5_000)));
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 1_000 });
        block.spend(1_000);
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 0 });
    }

    /// A droppable message drops and does not close, so the policy has nothing to bound:
    /// its deadline and its fragment extensions are what they were.
    #[test]
    fn the_policy_does_not_touch_a_droppable_message() {
        let steps = |no_progress_us: Option<u64>| {
            let conf = TxQueueConf {
                wait_before_drop_us: 100,
                max_wait_before_drop_fragments_us: 1_000,
                no_progress_us,
                ..TxQueueConf::of_snapshot(
                    &crate::policy::SessionPolicy::defaults(),
                    &crate::limits::SessionLimits::BUILD,
                )
            };
            let mut drop = PushDeadline::new(true, &conf);
            let mut seen = [drop.ask(); 5];
            for slot in seen.iter_mut().skip(1) {
                drop.spend(60);
                drop.next_fragment();
                *slot = drop.ask();
            }
            seen
        };
        assert_eq!(steps(None), steps(Some(10)));
    }

    /// Without the heap there is no probe stage and no deadline is a probe's: a sender asks for room with the wait its
    /// queue configuration gives, droppable or not, as each write of zenoh-pico's waits for its
    /// socket. Turned red by a deadline of this build reading as a probe, or asking with no wait.
    #[cfg(not(feature = "alloc"))]
    #[test]
    fn without_the_probe_stage_every_deadline_waits() {
        let conf = TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        for droppable in [true, false] {
            for deadline in [
                PushDeadline::new(droppable, &conf),
                PushDeadline::covered(droppable, &conf),
            ] {
                assert!(!deadline.is_probe(), "droppable {droppable}");
                let wait_us = match deadline.ask() {
                    RoomWait::Drop { wait_us } | RoomWait::Block { wait_us } => wait_us,
                };
                assert!(wait_us > 0, "droppable {droppable} asks with a wait");
            }
        }
    }

    /// A sender that may not wait asks for every frame and fragment of a message with no wait,
    /// whatever the policy says, blocking or droppable, past its first fragment too. The CONTROL
    /// is the ordinary deadline of the same blocking message, whose next fragment asks with the
    /// window. Turned red by a probe's chain that asks with the message's waits past its first
    /// fragment, a wait its sender may not make under the place it sends from.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_probe_asks_for_every_fragment_of_its_chain_with_no_wait() {
        let conf = blocking_conf(Some(100));
        let mut waits = PushDeadline::new(false, &conf);
        waits.next_fragment();
        assert_eq!(
            waits.ask(),
            RoomWait::Block { wait_us: 100 },
            "CONTROL: the window bounds an ordinary next fragment's wait"
        );
        let mut block = PushDeadline::probe(false, &conf);
        assert!(block.is_probe());
        assert_eq!(
            block.ask(),
            RoomWait::Block { wait_us: 0 },
            "the first frame waits for nothing"
        );
        block.next_fragment();
        assert!(block.is_probe());
        assert_eq!(
            block.ask(),
            RoomWait::Block { wait_us: 0 },
            "nor does the next fragment"
        );
        let mut whole = PushDeadline::probe(false, &blocking_conf(None));
        whole.next_fragment();
        assert_eq!(
            whole.ask(),
            RoomWait::Block { wait_us: 0 },
            "without the window either"
        );
        assert_eq!(
            whole.left_on_link(Some((400, 100)), None),
            300,
            "no window bounds what a link's own total leaves it"
        );
        let mut drop = PushDeadline::probe(true, &conf);
        assert_eq!(drop.ask(), RoomWait::Drop { wait_us: 0 });
        drop.next_fragment();
        assert_eq!(
            drop.ask(),
            RoomWait::Drop { wait_us: 0 },
            "a droppable chain waits for nothing either"
        );
    }

    /// Every deadline of a message credits its fragments as the queue it was sent under does.
    /// Turned red by a constructor that does not take the flag from its queue.
    #[cfg(feature = "tx-fragment-credit")]
    #[test]
    fn a_deadline_credits_its_fragments_as_its_queue_does() {
        for fragment_credit in [true, false] {
            let conf = TxQueueConf {
                fragment_credit,
                ..TxQueueConf::upstream()
            };
            for droppable in [true, false] {
                assert_eq!(
                    PushDeadline::new(droppable, &conf).credits_fragments(),
                    fragment_credit
                );
                assert_eq!(
                    PushDeadline::covered(droppable, &conf).credits_fragments(),
                    fragment_credit
                );
                #[cfg(feature = "alloc")]
                assert_eq!(
                    PushDeadline::probe(droppable, &conf).credits_fragments(),
                    fragment_credit
                );
                #[cfg(feature = "alloc")]
                assert_eq!(
                    PushDeadline::spent(droppable, &conf).credits_fragments(),
                    fragment_credit
                );
            }
        }
    }

    /// A sender that spent its wait asks without one and is no probe, so a lane with no room is
    /// its congestion and not a message left to it. Red if it waits, or is taken for a probe.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_spent_deadline_asks_without_a_wait_and_is_no_probe() {
        let conf = TxQueueConf::upstream();
        let mut block = PushDeadline::spent(false, &conf);
        assert!(!block.is_probe());
        block.next_fragment();
        assert_eq!(block.ask(), RoomWait::Block { wait_us: 0 });
        let mut drop = PushDeadline::spent(true, &conf);
        drop.next_fragment();
        assert_eq!(drop.ask(), RoomWait::Drop { wait_us: 0 });
    }

    /// The default is zenoh-pico's: an expired blocking message is dropped and the session kept,
    /// where the build states no value of `tx-expiry-keeps-session`.
    #[test]
    fn an_expired_blocking_message_keeps_the_session_by_default() {
        if crate::policy::TxExpiryKeepsSession::STATED {
            return;
        }
        assert_eq!(
            TxExpiry::of(&TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD
            )),
            TxExpiry::Kept
        );
    }

    /// With the policy off, as upstream zenoh's queue holds it, an expired blocking message closes
    /// the session; the policy on keeps it.
    #[test]
    fn the_policy_decides_whether_an_expired_blocking_message_closes_the_session() {
        let defaults = TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        for (keeps, expiry) in [(false, TxExpiry::Closing), (true, TxExpiry::Kept)] {
            let conf = TxQueueConf {
                expiry_keeps_session: keeps,
                ..defaults
            };
            assert_eq!(
                TxExpiry::of(&conf),
                expiry,
                "expiry keeps the session: {keeps}"
            );
        }
        assert_eq!(TxExpiry::of(&TxQueueConf::upstream()), TxExpiry::Closing);
    }

    /// The control: zenoh's default still drops after `wait_before_drop`.
    #[test]
    fn a_zenoh_droppable_message_still_waits_only_wait_before_drop() {
        let zenoh = TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        let drop = PushDeadline::new(true, &zenoh);
        assert_eq!(
            drop.ask(),
            RoomWait::Drop {
                wait_us: crate::session_init_params::WAIT_BEFORE_DROP_US
            }
        );
    }
}
