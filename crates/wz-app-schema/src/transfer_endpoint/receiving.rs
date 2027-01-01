// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages an endpoint receives: the places they are joined in, and what is answered.

use core::num::NonZeroU64;

use wz_session_core::duty_outbox::Duties;
use wz_session_core::transfer_procedure::{Receiving, ReceivingEvent, ReceivingState};

use super::{
    Admission, Endpoint, Event, Heard, Node, Offer, Options, Outcome, Owed, Put, Refusal, Says,
    Unjudged, Verdict, Written,
};
use crate::layout_table::{put_bytes, put_varint, take_varint};
use crate::piece_runs::{Added, Runs};
use crate::transfer_message::{
    self, AbortReason, Class, Cut, Message, NoPlace, Numbers, OfferResult, PieceOrder, PieceSize,
    Role, Roles, To, TransferPlan,
};

/// A message an endpoint answers with, or turns a receiver away with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reply {
    pub(super) class: Class,
    /// The node it is put to, where the program knows it.
    pub(super) node: Option<Node>,
    pub(super) numbers: Numbers,
}

/// How many bytes the answers of no place have. Each takes as many as its numbers do as varints, so
/// they are as many answers as their protocol's numbers are small, and 7 of the longest there are.
const ANSWERS_BYTES: usize = 1624;

/// The most bytes one takes: its head, its node, and a varint for every role.
const ANSWER_MOST: usize = 2 + 16 + 10 * Role::ALL.len();

const _: () = assert!(ANSWER_MOST <= u8::MAX as usize && ANSWER_MOST <= ANSWERS_BYTES);

/// The bit of an answer's first byte, which says its class, that says a node follows its head.
const HAS_NODE: u8 = 1 << 7;

/// The bit that says the session had no room for it: it is not put again before the next poll.
const HELD_UP: u8 = 1 << 6;

const _: () = assert!(Class::ALL.len() <= HELD_UP as usize);

/// The answers of transfers no place names, in the order they are to be put: what a place owes the
/// sender of the transfer it names is kept in the place ([`Word`]) and takes no room here.
///
/// Each is a byte of its class and two bits, a byte of its length, its node when it is known, and
/// the number of every role its class has a place for, as a varint. Zeroed bytes are none.
pub(super) struct Answers {
    bytes: [u8; ANSWERS_BYTES],
    len: u16,
}

impl Answers {
    /// Whether none waits to be put.
    const fn is_none(&self) -> bool {
        self.len == 0
    }

    /// Whether one more, whatever its numbers, may find no room.
    pub(super) const fn is_full(&self) -> bool {
        !self.has_room_for(1)
    }

    const fn has_room_for(&self, answers: usize) -> bool {
        self.len as usize + answers * ANSWER_MOST <= ANSWERS_BYTES
    }

    /// The first byte and the length of the one at `at`, one of the places they begin at; `None`
    /// past the last.
    fn head(&self, at: usize) -> Option<(u8, usize)> {
        let held = self.bytes.get(..usize::from(self.len))?;
        let [head, len] = *held.get(at..)?.first_chunk::<2>()?;
        Some((head, usize::from(len)))
    }

    /// Where the first one stands that may be put now.
    pub(super) fn first(&self) -> Option<usize> {
        let mut at = 0usize;
        while let Some((head, len)) = self.head(at) {
            if head & HELD_UP == 0 {
                return Some(at);
            }
            at = at.checked_add(len)?;
        }
        None
    }

    /// Where the last one stands.
    fn last(&self) -> Option<usize> {
        let (mut last, mut at) = (None, 0usize);
        while let Some((_, len)) = self.head(at) {
            last = Some(at);
            at = at.checked_add(len)?;
        }
        last
    }

    /// Put `reply`, a message of `roles`, behind the others. `None`, and none more, where there is
    /// no room for it.
    fn push(&mut self, reply: &Reply, roles: &Roles) -> Option<()> {
        let from = usize::from(self.len);
        let out = self.bytes.get_mut(from..)?;
        let mut at = 2;
        if let Some(node) = &reply.node {
            put_bytes(out, &mut at, &node.to_le_bytes())?;
        }
        for (role, _) in roles.placed() {
            put_varint(out, &mut at, reply.numbers.or_zero(role))?;
        }
        let has_node = if reply.node.is_some() { HAS_NODE } else { 0 };
        *out.first_chunk_mut()? = [reply.class as u8 | has_node, u8::try_from(at).ok()?];
        self.len = u16::try_from(from.checked_add(at)?).ok()?;
        Some(())
    }

    /// The one at `at`, a message of `plan`.
    fn read(&self, at: usize, plan: &TransferPlan<'_>) -> Option<Reply> {
        let (head, len) = self.head(at)?;
        let class = *Class::ALL.get(usize::from(head & !(HAS_NODE | HELD_UP)))?;
        let mut rest = self.bytes.get(at..)?.get(2..len)?;
        let node = match head & HAS_NODE {
            0 => None,
            _ => {
                let (node, after) = rest.split_first_chunk()?;
                rest = after;
                Some(Node::from_le_bytes(*node))
            }
        };
        let mut numbers = Numbers::NONE;
        for (role, _) in plan.class(class)?.roles.placed() {
            numbers.set(role, take_varint(&mut rest).ok()?);
        }
        Some(Reply {
            class,
            node,
            numbers,
        })
    }

    /// The one at `at` is done with: the ones behind it move up.
    fn remove(&mut self, at: usize) {
        let held = usize::from(self.len);
        let Some((_, len)) = self.head(at) else {
            return;
        };
        let after = at.saturating_add(len);
        if after <= held {
            self.bytes.copy_within(after..held, at);
            self.len = self.len.saturating_sub(len as u16);
        }
    }

    /// The one at `at` waits for the next poll.
    fn hold_up(&mut self, at: usize) {
        if let Some(head) = self.bytes.get_mut(at) {
            *head |= HELD_UP;
        }
    }

    /// Those held up may be put again.
    fn let_go(&mut self) {
        let mut at = 0usize;
        while let Some((_, len)) = self.head(at) {
            if let Some(head) = self.bytes.get_mut(at) {
                *head &= !HELD_UP;
            }
            at = at.saturating_add(len);
        }
    }
}

/// A word a place owes the sender of the transfer it names ([`Words`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Word {
    /// The transfer offered is taken.
    Taken = 1,
    /// It is refused, for the cause the place keeps.
    Refused,
    /// The message is there.
    There,
    /// It is not.
    NotThere,
    /// The sender's giving it up is heard.
    AbortHeard,
    /// This side gives it up.
    Abort,
}

impl Word {
    /// Whether it and `other` answer one question, of which the later word is the answer.
    fn replaces(self, other: Self) -> bool {
        let question = |word| match word {
            Self::Taken | Self::Refused => 0,
            Self::There | Self::NotThere => 1,
            Self::AbortHeard => 2,
            Self::Abort => 3,
        };
        question(self) == question(other)
    }
}

/// The words a place owes, in the order they came to be owed: 3 bits each, the first lowest, and
/// [`Self::WAITS`]. They answer 4 questions, one word each at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Words(u16);

impl Words {
    const NONE: Self = Self(0);

    /// The session had no room for the first: none is put again before the next poll.
    const WAITS: u16 = 1 << 15;

    const fn is_none(self) -> bool {
        self.0 & !Self::WAITS == 0
    }

    const fn waits(self) -> bool {
        self.0 & Self::WAITS != 0
    }

    fn each(self) -> impl Iterator<Item = Word> {
        (0..4u16).map_while(move |nth| match (self.0 & !Self::WAITS) >> (3 * nth) & 7 {
            1 => Some(Word::Taken),
            2 => Some(Word::Refused),
            3 => Some(Word::There),
            4 => Some(Word::NotThere),
            5 => Some(Word::AbortHeard),
            6 => Some(Word::Abort),
            _ => None,
        })
    }

    /// These without what `word` replaces, and then `last`.
    fn without(self, word: Word, last: Option<Word>) -> Self {
        let kept = self.each().filter(|owed| !word.replaces(*owed));
        let (mut words, mut at) = (self.0 & Self::WAITS, 0u32);
        for word in kept.chain(last) {
            words |= u16::from(word as u8) << at;
            at = at.saturating_add(3);
        }
        Self(words)
    }
}

/// What ended a message being received before it was whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// A piece said the message cannot become whole.
    Broken,
    /// Its sender said it had sent every piece, and one had not arrived.
    Incomplete,
    /// Its sender gave it up.
    Aborted,
    /// It was silent for longer than it may.
    Lease,
    /// The program gave it up.
    Cancelled,
    /// A piece of it was written in another version of the protocol.
    Version,
    /// No link reaches its sender any more.
    Gone,
    /// The program rejected it whole.
    Rejected,
}

impl Failure {
    /// Every failure.
    pub const ALL: [Self; 8] = [
        Self::Broken,
        Self::Incomplete,
        Self::Aborted,
        Self::Lease,
        Self::Cancelled,
        Self::Version,
        Self::Gone,
        Self::Rejected,
    ];

    /// The word a machine reads for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Broken => "broken",
            Self::Incomplete => "incomplete",
            Self::Aborted => "aborted",
            Self::Lease => "lease",
            Self::Cancelled => "cancelled",
            Self::Version => "version",
            Self::Gone => "gone",
            Self::Rejected => "rejected",
        }
    }
}

/// A place a message is received in.
pub struct PlaceSlot {
    receiving: Receiving,
    /// What this side says of the transfer it names, whose numbers are its sender's: how long its
    /// pieces are as this side answered (`piece_bytes`, 0 when the protocol says none), how long
    /// it may be silent (`lease_ms`, 0 for ever), and why this side gives it up (`reason`).
    numbers: Numbers,
    /// The node that offered it.
    node: Option<Node>,
    /// Whether that transfer was offered again: its first piece may be another's of the same id,
    /// of a sender that started over.
    again: bool,
    /// Whether another transfer has taken the id of the one it names, which it no longer answers
    /// to.
    renamed: bool,
    /// How many bytes the message has, once that is known.
    total: Option<u64>,
    /// How long its first piece was.
    first: Option<u64>,
    arrived: Runs,
    /// When what it waits for is over.
    due: Option<u64>,
    why: Failure,
    /// The reason its sender gave it up for.
    said: Option<u64>,
    /// When a word of its transfer was last heard. A place lingers from then, not from when it
    /// came to linger: no word of the transfer is on its way longer than the lease after it, by
    /// which the time a sender made again keeps quiet is reckoned.
    heard_ms: u64,
    /// The transfer it named when it was given to another, by its name alone, while a word on it
    /// may still come.
    former: Option<Former>,
    /// Whether the last piece heard under the name of its transfer left that one's message
    /// unfinished, where that alone tells the rest of a message that failed from the next one
    /// ([`tells_the_rest`]).
    unfinished: bool,
    /// Whether the program is still to be told that a message under the name of its failed one was
    /// passed over up to its last piece.
    passed: bool,
    /// Whether the program was told of what it holds.
    told: bool,
    /// Whether the program is still to be told of a transfer that opened with its first piece.
    opened: bool,
    /// What a transfer the program judged is answered when it is not taken.
    refusal: Refusal,
    /// The words its transfer's sender is still to be told.
    owes: Words,
}

impl Default for PlaceSlot {
    /// A place of no transfer.
    // Out of line: it is made by the one that lends the places and by the endpoint that empties
    // them.
    #[inline(never)]
    fn default() -> Self {
        let (receiving, _) = Receiving::new();
        Self {
            receiving,
            numbers: Numbers::NONE,
            node: None,
            again: false,
            renamed: false,
            total: None,
            first: None,
            arrived: Runs::NONE,
            due: None,
            why: Failure::Broken,
            said: None,
            heard_ms: 0,
            former: None,
            unfinished: false,
            passed: false,
            told: false,
            opened: false,
            refusal: Refusal::Busy,
            owes: Words::NONE,
        }
    }
}

impl PlaceSlot {
    /// Whether it has a word to put now.
    pub(super) fn owes_now(&self) -> bool {
        !self.owes.is_none() && !self.owes.waits()
    }

    /// Nothing of its message has arrived.
    fn empty(&mut self) {
        self.total = self.numbers.get(Role::Total);
        self.first = None;
        self.arrived = Runs::NONE;
        self.numbers.set(Role::Reason, 0);
        self.said = None;
    }

    /// How long it may be silent, when that is bounded.
    #[inline]
    fn silent_ms(&self) -> Option<u64> {
        Some(self.numbers.or_zero(Role::LeaseMs)).filter(|ms| *ms != 0)
    }

    /// How long it still names its transfer once that is over, since the last message of it heard.
    #[inline]
    fn linger_ms(&self, options: &Options) -> u64 {
        linger_ms(&self.numbers, options)
    }

    /// Whether it may be given to another transfer: the one it names is over, and the one it
    /// remembers from before is no failure still to be told apart, which only it does. One whose
    /// own name nothing more is asked of takes that one's name with it.
    fn gives_way(&self, now_ms: u64, options: &Options, plan: &TransferPlan<'_>) -> bool {
        let over = matches!(
            self.state(),
            ReceivingState::Returned | ReceivingState::Lost
        );
        let keeps = |former: Former| former.stays(now_ms, options, plan);
        let gives = !self.renamed && !self.former.is_some_and(keeps);
        over && !self.passed && (gives || !is_asked_of(plan, self.unfinished))
    }

    /// What it remembers of the transfer it names once it is given to another.
    fn remembered(&self) -> Option<Former> {
        let word = end_word_of(self.state())?;
        let mut numbers = self.numbers;
        numbers.set(Role::Moved, self.arrived.bytes() as u64);
        Some(Former {
            numbers,
            heard_ms: self.heard_ms,
            word,
            why: self.why,
            cut_short: self.is_cut_short(),
            passed: false,
        })
    }

    /// Whether its transfer failed by this side's word alone (`Receiving::SEND_ABORT`): neither its
    /// sender gave it up nor asked its end.
    fn gave_up(&self) -> bool {
        end_word_of(self.state()) == Some(EndWord::NotThere)
            && !matches!(self.why, Failure::Aborted | Failure::Incomplete)
    }

    /// Whether its transfer failed and more of that one's message may come.
    fn is_cut_short(&self) -> bool {
        self.unfinished && end_word_of(self.state()) == Some(EndWord::NotThere)
    }

    /// Whether what came `from` a node is another's than its transfer, both known.
    fn is_of_another(&self, from: Option<Node>) -> bool {
        self.node
            .is_some_and(|node| from.is_some_and(|from| from != node))
    }

    #[inline]
    fn state(&self) -> ReceivingState {
        self.receiving.state()
    }

    pub(super) fn due_ms(&self) -> Option<u64> {
        self.due
    }

    /// Whether the program is to be told something of it.
    #[inline]
    pub(super) fn tells(&self) -> bool {
        self.opened
            || self.passed
            || self.former.is_some_and(|former| former.passed)
            || match self.state() {
                ReceivingState::Failed => true,
                ReceivingState::Deciding => !self.told,
                state => !self.told && holding_of(state).is_some(),
            }
    }

    /// Whether it names the transfer `called` states the numbers of.
    fn names(&self, called: &Numbers) -> bool {
        !self.renamed && self.named(called)
    }

    /// Whether its numbers are those of that transfer, the place renamed or not.
    #[inline]
    fn named(&self, called: &Numbers) -> bool {
        self.state() != ReceivingState::Free && self.numbers.same_transfer(called)
    }

    /// Its message is given up for `why` and, to its sender, `reason`.
    #[inline]
    fn fails_for(&mut self, why: Failure, reason: u64) {
        self.why = why;
        self.numbers.set(Role::Reason, reason);
    }

    /// A message of the transfer it names was heard: a place that lingers counts its time again
    /// from now, as the transfer's sender is still there to ask.
    #[inline]
    fn heard(&mut self, now_ms: u64, options: &Options) {
        self.heard_ms = self.heard_ms.max(now_ms);
        if clock_of(self.state()) == Some(Clock::Linger) {
            let linger_ms = self.linger_ms(options);
            self.due = Some(self.heard_ms.saturating_add(linger_ms));
        }
    }

    /// Join the piece `message` to its message, whose bytes are kept in `room`. No piece is
    /// longer than `takes`, or than this side answered.
    #[inline]
    fn join(
        &mut self,
        message: &Message<'_>,
        plan: &TransferPlan<'_>,
        takes: usize,
        room: &mut [u8],
    ) -> Joined {
        if self.state() != ReceivingState::Receiving {
            return Joined::Nothing;
        }
        let agreed = self.numbers.or_zero(Role::PieceBytes);
        let most = match agreed {
            0 => u64::try_from(takes).unwrap_or(u64::MAX),
            agreed => agreed,
        };
        if message.chunk.len() as u64 > most {
            return Joined::Wrong;
        }
        let stated = message.role(Role::Total);
        if stated.is_some() && self.total.is_some() && stated != self.total {
            return Joined::Wrong;
        }
        let total = self.total.or(stated);
        let front = self.arrived.front();
        let cut = Cut {
            // Pieces of a size agreed on are all as long as the first, but the last.
            piece_size: plan
                .piece_size
                .or((agreed != 0).then_some(PieceSize::First)),
            total_max: total_max(plan, room.len()),
            total,
            first: self.first,
            next: (plan.order == PieceOrder::Arrival).then_some(front as u64),
        };
        let start = match cut.place(message) {
            Ok(start) => start,
            // It may be placed once the first piece comes, when it comes again.
            Err(NoPlace::FirstPieceMissing) if plan.order != PieceOrder::Strict => {
                return Joined::Nothing
            }
            Err(_) => return Joined::Wrong,
        };
        let Ok(start) = usize::try_from(start) else {
            return Joined::Wrong;
        };
        // The cut holds the end inside the place.
        let end = start + message.chunk.len();
        let last = is_last(message);
        let total = total.or(last.then_some(end as u64));
        if (last && total != Some(end as u64))
            || (plan.order == PieceOrder::Strict && start > front)
        {
            return Joined::Wrong;
        }
        self.total = total;
        match self.arrived.put(room, start, message.chunk) {
            Added::New => {}
            Added::Held | Added::Full => return Joined::Nothing,
            Added::Outside => return Joined::Wrong,
        }
        if start == 0 {
            self.first = Some(message.chunk.len() as u64);
        }
        match total == Some(self.arrived.front() as u64) {
            true => Joined::Whole,
            false => Joined::Part,
        }
    }
}

/// A transfer a place named before it was given to another, by its name alone: an offer of it is
/// late and opens nothing, and its end is answered as it ended, while a word on it may still come.
#[derive(Clone, Copy)]
struct Former {
    /// Its numbers as the place had them, with the bytes of it that had come (`moved`).
    numbers: Numbers,
    /// When a word of it was last heard.
    heard_ms: u64,
    /// Whether its message is there.
    word: EndWord,
    /// Why it is not, where it is not.
    why: Failure,
    /// Whether it failed and more of its message may come ([`PlaceSlot::is_cut_short`]).
    cut_short: bool,
    /// Whether the program is still to be told that the last of it was passed over.
    passed: bool,
}

impl Former {
    /// When no word on it may come any more. A failure is remembered as long as its place would
    /// have lingered; a message there for a lease, by when its sender takes the id up again and a
    /// late end is answered done by a stranger as by the place.
    fn until_ms(&self, options: &Options) -> u64 {
        let ms = match self.word {
            EndWord::There => self.numbers.or_zero(Role::LeaseMs),
            EndWord::NotThere => linger_ms(&self.numbers, options),
        };
        self.heard_ms.saturating_add(ms)
    }

    /// Whether a word on it may still come at `now_ms`.
    fn remembers(&self, now_ms: u64, options: &Options) -> bool {
        now_ms < self.until_ms(options)
    }

    /// Whether it is a failure of which something may still be asked at `now_ms`, or told.
    fn stays(&self, now_ms: u64, options: &Options, plan: &TransferPlan<'_>) -> bool {
        self.passed
            || self.word == EndWord::NotThere
                && self.remembers(now_ms, options)
                && is_asked_of(plan, self.cut_short)
    }
}

/// Whether `message`, a piece, says it is the last of its message.
#[inline]
fn is_last(message: &Message<'_>) -> bool {
    message.role(Role::Last).is_some_and(|last| last != 0)
}

/// Whether the rest of a failed message of `plan`'s protocol is told by its name, up to a piece
/// that says it is the last: in arrival order a piece says no place, and nothing is offered. Where
/// none says it is the last, nothing would end the rest.
fn tells_the_rest(plan: &TransferPlan<'_>) -> bool {
    let piece = plan.class(Class::Piece);
    plan.order == PieceOrder::Arrival
        && plan.class(Class::Offer).is_none()
        && piece.is_some_and(|row| row.roles.cell(Role::Last).is_some())
}

/// Whether something heard late may still ask for a transfer of `plan`'s that is over, whose message
/// is `unfinished` or not: where the rest of it is told by its name alone, nothing does past its end.
fn is_asked_of(plan: &TransferPlan<'_>, unfinished: bool) -> bool {
    unfinished || !tells_the_rest(plan) || plan.class(Class::End).is_some()
}

/// How long a place still names the transfer `numbers` are of once that is over, since the last
/// message of it heard: what the transfer's lease holds its sender's asking and a message's way to,
/// or the node's own time where that is longer.
#[inline]
fn linger_ms(numbers: &Numbers, options: &Options) -> u64 {
    let quiet = numbers.or_zero(Role::LeaseMs).saturating_mul(2);
    quiet.max(options.linger_ms)
}

/// The largest message of `plan`'s protocol a place of `place_bytes` takes.
#[inline]
fn total_max(plan: &TransferPlan<'_>, place_bytes: usize) -> u64 {
    plan.total_max.min(place_bytes as u64)
}

/// Who gave a transfer up, as the abort `message` says; `sender` sent it and did where it says
/// no one.
#[inline]
pub(super) fn given_up_by(message: &Message<'_>, sender: u64) -> u64 {
    message.role(Role::Initiator).unwrap_or(sender)
}

/// The transfer `numbers` are of, as the program is told of it.
fn offer_of(numbers: &Numbers) -> Offer {
    Offer {
        id: numbers.or_zero(Role::Id),
        sender: numbers.get(Role::Sender),
        target: numbers.get(Role::Target),
        key: numbers.get(Role::Key),
        total: numbers.get(Role::Total),
    }
}

impl Endpoint<'_, '_> {
    /// Put a message of `class` to `node` behind the other answers: what `numbers` say, and what
    /// this side `says` of their transfer. Counted lost where there is no room.
    // Out of line: three answers are put so, and each inlined copy carried the encoding.
    #[inline(never)]
    pub(super) fn reply(&mut self, class: Class, node: Option<Node>, numbers: Numbers, says: Says) {
        if let Some(reply) = self.worded(class, node, numbers, says) {
            self.queue(&reply);
        }
    }

    /// Put `reply` behind the other answers.
    #[inline(never)]
    fn queue(&mut self, reply: &Reply) {
        if let Some(row) = self.plan.class(reply.class) {
            if self.answers.push(reply, row.roles).is_none() {
                self.answer_lost();
            }
        }
    }

    /// The message of `class` to `node` of what `numbers` say and what this side `says` of their
    /// transfer; `None` where the protocol has no such message, or does not name the result that
    /// refuses the transfer.
    fn worded(
        &self,
        class: Class,
        node: Option<Node>,
        mut numbers: Numbers,
        says: Says,
    ) -> Option<Reply> {
        self.plan.class(class)?;
        let refused = match says {
            Says::Refused(refusal) => Some(refusal),
            _ => None,
        };
        let result = match says {
            Says::Nothing => 0,
            Says::Accepted => self.plan.result(OfferResult::Accepted).unwrap_or(0),
            Says::NotHeld | Says::Refused(_) => {
                let result = refused.map_or(OfferResult::NotHeld, Refusal::result);
                self.plan.result(result)?
            }
        };
        // The bytes of a message there is room for: those of a place, or what a refusal for want
        // of room told.
        let room = match refused {
            Some(Refusal::NoRoom { room }) => room,
            _ => self.place_bytes as u64,
        };
        let retry_ms = refused.map_or(0, |_| self.options.retry_min_ms);
        numbers.set(Role::Version, self.plan.version.unwrap_or(0));
        // What answers an abort says who gave the transfer up, which its caller read off the abort.
        if class != Class::AbortAnswer {
            numbers.set(Role::Initiator, self.options.me);
        }
        numbers.set(Role::Result, result);
        numbers.set(Role::Room, room);
        numbers.set(Role::RetryMs, retry_ms);
        Some(Reply {
            class,
            node,
            numbers,
        })
    }

    /// What came of the answer at `at`: one the session had no room for is put again after the next
    /// poll; any other is done with, or cannot be put.
    #[inline(never)]
    pub(super) fn replied(&mut self, at: usize, outcome: Outcome) {
        match outcome {
            Outcome::Later => self.answers.hold_up(at),
            Outcome::Sent | Outcome::Unreachable => self.answers.remove(at),
        }
    }

    /// Write the answer at `at` into `out`.
    #[inline(never)]
    pub(super) fn write_answer(&self, at: usize, out: &mut [u8]) -> Option<Written> {
        let reply = self.answers.read(at, &self.plan)?;
        let len = transfer_message::write(&self.plan, reply.class, &reply.numbers, out)?;
        Some((reply.class, reply.node, len))
    }

    /// Count an answer no one is put, as there was no room for it: its sender asks again, or gives
    /// up as it would where the network lost it. The log tells of the first and of each doubling.
    #[cold]
    pub fn answer_lost(&mut self) {
        self.answers_lost = self.answers_lost.saturating_add(1);
        if self.answers_lost.is_power_of_two() {
            wz_session_core::diag_warn!(
                "transfer: {} answers found no room and were not put",
                self.answers_lost
            );
        }
    }

    /// Whether what answers one more message of a transfer no place names, an offer there is no
    /// place for among them, may find no room until an answer is put: by [`Self::pending`], or by
    /// [`Self::answer_now`]. A message of a transfer a place names needs none.
    #[inline]
    pub fn answers_full(&self) -> bool {
        self.answers.is_full()
    }

    /// Write the last such answer into `out` and be done with it, whatever comes of its put: for a
    /// caller that can put it at once while [`Self::answers_full`]. `None` when there is none, or
    /// it cannot be put.
    #[inline(never)]
    pub fn answer_now<'b>(&mut self, out: &'b mut [u8]) -> Option<Put<'b>> {
        let at = self.answers.last()?;
        // What comes of a put of it on its way is no other answer's.
        if self.written == Some(Owed::Reply(at)) {
            self.written = None;
        }
        let written = self.write_answer(at, out);
        self.answers.remove(at);
        let (class, node, len) = written?;
        let row = self.plan.class(class)?;
        if row.to == To::Node && node.is_none() {
            return None;
        }
        Some(Put {
            class,
            channel: usize::from(row.channel),
            to: row.to,
            node,
            alone: false,
            bytes: out.get(..len)?,
        })
    }

    /// The place at `at` owes the sender of its transfer `word`.
    // Written when it is put, from the place: it takes no room, so every place can owe its words.
    fn owe(&mut self, at: usize, word: Word) {
        if let Some(place) = self.places.get_mut(at) {
            place.owes = place.owes.without(word, Some(word));
            self.places_owe = true;
            // What comes of a put of the same word on its way says nothing of this one.
            if self.written == Some(Owed::Word(at, word)) {
                self.written = None;
            }
        }
    }

    /// The first word a place owes that may be put now.
    // Out of line: asked for before each piece, and there only where a place owes one.
    #[inline(never)]
    pub(super) fn owed_by_places(&mut self) -> Option<Owed> {
        let first = |(at, place): (usize, &PlaceSlot)| {
            let word = place.owes.each().next().filter(|_| !place.owes.waits());
            word.map(|word| Owed::Word(at, word))
        };
        if let Some(owed) = self.places.iter().enumerate().find_map(first) {
            return Some(owed);
        }
        self.places_owe = false;
        None
    }

    /// The message that says `word` of the transfer the place at `at` names.
    fn word_of(&self, at: usize, word: Word) -> Option<Reply> {
        let place = self.places.get(at)?;
        let (class, says) = match word {
            Word::Taken => (Class::Answer, Says::Accepted),
            Word::Refused => (Class::Answer, Says::Refused(place.refusal)),
            Word::There => (Class::EndAnswer, Says::Accepted),
            Word::NotThere => (Class::EndAnswer, Says::NotHeld),
            Word::AbortHeard => (Class::AbortAnswer, Says::Accepted),
            Word::Abort => (Class::Abort, Says::Nothing),
        };
        let mut numbers = place.numbers;
        numbers.set(Role::Receiver, self.options.me);
        numbers.set(Role::Moved, place.arrived.bytes() as u64);
        self.worded(class, place.node, numbers, says)
    }

    /// Write `word` of the place at `at` into `out`.
    #[inline(never)]
    pub(super) fn write_word(&self, at: usize, word: Word, out: &mut [u8]) -> Option<Written> {
        let reply = self.word_of(at, word)?;
        let len = transfer_message::write(&self.plan, reply.class, &reply.numbers, out)?;
        Some((reply.class, reply.node, len))
    }

    /// What came of `word` of the place at `at`, as [`Self::replied`] says of a reply.
    #[inline(never)]
    pub(super) fn word_said(&mut self, at: usize, word: Word, outcome: Outcome) {
        if let Some(place) = self.places.get_mut(at) {
            match outcome {
                Outcome::Later => place.owes.0 |= Words::WAITS,
                Outcome::Sent | Outcome::Unreachable => {
                    place.owes = place.owes.without(word, None);
                }
            }
        }
    }

    /// What the session had no room for may be put again.
    #[inline(never)]
    pub(super) fn say_again(&mut self) {
        self.held_up_until = None;
        self.answers.let_go();
        for place in self.places.iter_mut() {
            place.owes.0 &= !Words::WAITS;
            self.places_owe |= !place.owes.is_none();
        }
    }

    /// Have the words the place at `at` owes said among the answers of no place, as it is given to
    /// another transfer. `false`, the words where they were, when there is not room enough.
    #[inline(never)]
    fn hand_over(&mut self, at: usize) -> bool {
        let owes = self.places.get(at).map_or(Words::NONE, |place| place.owes);
        if owes.is_none() {
            return true;
        }
        if !self.answers.has_room_for(owes.each().count()) {
            return false;
        }
        for word in owes.each() {
            if let Some(reply) = self.word_of(at, word) {
                self.queue(&reply);
            }
        }
        if let Some(place) = self.places.get_mut(at) {
            place.owes = Words::NONE;
        }
        // What comes of a word on its way is not the next transfer's.
        if matches!(self.written, Some(Owed::Word(of, _)) if of == at) {
            self.written = None;
        }
        true
    }

    /// Say `class` to what was `heard`, whose transfer no place names, and what this side `says`
    /// of it; `moved` is how many bytes are said to have come.
    // Out of line: four handlers answer so, and each inlined copy carried the reading of the
    // transfer's numbers and the moves of the reply.
    #[inline(never)]
    fn say_to(&mut self, heard: &Heard<'_>, class: Class, says: Says, moved: u64) {
        let message = &heard.message;
        let sender = message.numbers.or_zero(Role::Sender);
        let mut numbers = message.numbers.of_transfer();
        numbers.set(Role::Receiver, self.options.me);
        numbers.set(Role::Moved, moved);
        numbers.set(Role::Initiator, given_up_by(message, sender));
        self.reply(class, heard.from, numbers, says);
    }

    /// Whether `message` is to this node and to no other, so that it is the one to answer.
    fn is_addressed(&self, message: &Message<'_>) -> bool {
        let row = self.plan.class(message.class);
        message.role(Role::Receiver).is_some() || row.is_some_and(|row| row.to == To::Node)
    }

    /// The place that names the transfer `message` is of, or `renamed`, the one that did until the
    /// pieces of another message took its name.
    // Out of line: every message heard is looked for, and each inlined copy carried the comparison
    // of four numbers either side may leave unsaid.
    #[inline(never)]
    fn place_of(&self, message: &Message<'_>, renamed: bool) -> Option<usize> {
        let is = |place: &PlaceSlot| place.renamed == renamed && place.named(&message.numbers);
        self.places.iter().position(is)
    }

    /// [`Self::place_of`] the piece `heard`. Where the rest of a failed message is told by its name
    /// ([`tells_the_rest`]), it is told by its node as well: a sender made again under another
    /// node goes on with none of the former's.
    #[inline(never)]
    fn place_of_piece(&self, heard: &Heard<'_>) -> Option<usize> {
        let (message, from) = (&heard.message, heard.from);
        if !tells_the_rest(&self.plan) {
            return self.place_of(message, false);
        }
        let named = |place: &PlaceSlot| place.names(&message.numbers);
        let its = |place: &PlaceSlot| place.is_cut_short() && !place.is_of_another(from);
        let mut places = self.places.iter();
        places
            .position(|place| named(place) && its(place))
            .or_else(|| {
                let mut places = self.places.iter();
                places.position(|place| named(place) && !place.is_cut_short())
            })
    }

    /// [`PlaceSlot::heard`] of the place at `at`.
    #[inline(never)]
    fn heard(&mut self, at: usize, now_ms: u64) {
        if let Some(place) = self.places.get_mut(at) {
            place.heard(now_ms, &self.options);
        }
    }

    /// Tell the machine of the place at `at` that `event` happened, and do what it asks for.
    fn drive_place(&mut self, at: usize, event: ReceivingEvent, now_ms: u64) {
        let Some(place) = self.places.get_mut(at) else {
            return;
        };
        let before = place.state();
        let asked = place.receiving.drive(event);
        self.follow(at, before, asked, now_ms);
    }

    /// Do what the machine of the place at `at`, which was in `before`, asked for.
    #[inline(never)]
    fn follow(&mut self, at: usize, before: ReceivingState, asked: Duties, now_ms: u64) {
        let Some(place) = self.places.get_mut(at) else {
            return;
        };
        let state = place.state();
        // What tells the rest of a failed message is its name, so the time the name stays is not
        // over a lease after the silence that failed it: a rest as late as that is no message.
        let fails = state == ReceivingState::Failed && before != state;
        if fails && tells_the_rest(&self.plan) {
            place.heard_ms = place.heard_ms.max(now_ms);
        }
        // The time counted is its state's clock's: a move that keeps the clock keeps the time.
        if clock_of(state) != clock_of(before) || asked.has(Receiving::COUNT_TIME) {
            place.due = None;
        }
        if asked.has(Receiving::COUNT_TIME) {
            let (from, wait) = match clock_of(state) {
                Some(Clock::Decision) => (now_ms, Some(self.options.decide_ms)),
                Some(Clock::Judgement) => (now_ms, Some(self.options.judge_ms)),
                Some(Clock::Lease) => (now_ms, place.silent_ms()),
                Some(Clock::Linger) => (place.heard_ms, Some(place.linger_ms(&self.options))),
                None => (now_ms, None),
            };
            place.due = wait.map(|ms| from.saturating_add(ms));
        }
        if asked.has(Receiving::TELL_PROGRAM) {
            match told_of(state) {
                Some(Told::Offer | Told::Message) => place.told = false,
                // A failure is told for the state it leaves the place in, until it is.
                Some(Told::Failure) | None => {}
            }
        }
        self.say_for(at, asked, state);
    }

    /// Say what the machine of the place at `at`, now in `state`, asked for.
    fn say_for(&mut self, at: usize, asked: Duties, state: ReceivingState) {
        if asked.has(Receiving::ANSWER_OFFER) {
            match offer_word_of(state) {
                Some(OfferWord::Taken) => self.owe(at, Word::Taken),
                Some(OfferWord::Refused) => self.owe(at, Word::Refused),
                None => {}
            }
        }
        if asked.has(Receiving::ANSWER_END) {
            match end_word_of(state) {
                Some(EndWord::There) => self.owe(at, Word::There),
                Some(EndWord::NotThere) => self.owe(at, Word::NotThere),
                None => {}
            }
        }
        if asked.has(Receiving::ANSWER_ABORT) {
            self.owe(at, Word::AbortHeard);
        }
        if asked.has(Receiving::SEND_ABORT) {
            self.owe(at, Word::Abort);
        }
    }

    /// End the transfer of the place at `at` by `event`, for `why` and, to its sender, `reason`.
    // Out of line: seven handlers end a transfer so.
    #[inline(never)]
    fn fail(&mut self, at: usize, event: ReceivingEvent, why: Failure, reason: u64, now_ms: u64) {
        let Some(place) = self.places.get_mut(at) else {
            return;
        };
        if place.state() == ReceivingState::Receiving {
            place.fails_for(why, reason);
        }
        self.drive_place(at, event, now_ms);
    }

    /// A sender offers a transfer.
    pub(super) fn offered(&mut self, heard: &Heard<'_>) {
        let message = &heard.message;
        let again = self
            .place_of(message, false)
            .map(|at| self.offered_again(at, heard));
        if again.is_none() && self.offered_late(heard) {
            return;
        }
        let refused = match again {
            Some(Again::Same) => return,
            Some(Again::Other) => Err(Refusal::Busy),
            Some(Again::Over) | None => self.open(heard),
        };
        if let Err(refusal) = refused {
            self.say_to(heard, Class::Answer, Says::Refused(refusal), 0);
        }
    }

    /// Whether what was `heard` offers a transfer a place remembers since it was given to another:
    /// an offer of it sent before its first piece, late. Given a place, it would open a message
    /// the program has had, or one its sender was told is not there. A protocol with no id cannot
    /// tell it from the next message, and passes none over.
    fn offered_late(&mut self, heard: &Heard<'_>) -> bool {
        self.plan.id_count.is_some() && self.former_heard(heard).is_some()
    }

    /// The transfer what was `heard` is of, which a place remembers since it was given to
    /// another, while a word on it may still come. A failure is remembered from the last word on
    /// it heard, as its place lingered.
    #[inline(never)]
    fn former_heard(&mut self, heard: &Heard<'_>) -> Option<Former> {
        let (now_ms, options) = (heard.now_ms, &self.options);
        let of = |former: &&mut Former| {
            former.remembers(now_ms, options)
                && former.numbers.same_transfer(&heard.message.numbers)
        };
        let mut formers = self
            .places
            .iter_mut()
            .filter_map(|place| place.former.as_mut());
        let former = formers.find(of)?;
        if former.word == EndWord::NotThere {
            former.heard_ms = former.heard_ms.max(now_ms);
        }
        Some(*former)
    }

    /// Say `class` to what was `heard` of the transfer `former` is, as its place said of it, and
    /// what this side `says`.
    #[inline(never)]
    fn say_of_former(&mut self, heard: &Heard<'_>, former: Former, class: Class, says: Says) {
        let message = &heard.message;
        let sender = message.numbers.or_zero(Role::Sender);
        let mut numbers = former.numbers;
        numbers.set(Role::Receiver, self.options.me);
        numbers.set(Role::Initiator, given_up_by(message, sender));
        self.reply(class, heard.from, numbers, says);
    }

    /// The transfer what was `heard` offers is named by the place at `at` already.
    fn offered_again(&mut self, at: usize, heard: &Heard<'_>) -> Again {
        let (message, now_ms) = (&heard.message, heard.now_ms);
        let Some(place) = self.places.get_mut(at) else {
            return Again::Over;
        };
        // Offers state the same numbers, so those of one name are the same but for their bytes.
        let same = place.numbers.get(Role::Total) == message.role(Role::Total);
        // What has no id and is over, or whole, is not what is offered now.
        let its = same && self.plan.id_count.is_some();
        let held = holding_of(place.state()).is_some();
        let over = match place.state() {
            // What is answered is the program's, and it has not said.
            ReceivingState::Deciding if same => return Again::Same,
            ReceivingState::Deciding => return Again::Other,
            _ if held && !its => return Again::Other,
            ReceivingState::Receiving if !same => return Again::Other,
            ReceivingState::Returned => !its,
            // An offer under the id of a transfer that failed is late while the place lingers: the
            // sender takes the id up again only after it, by its quiet time. Answered, it would
            // start the failed message again under a sender that was told it is not there.
            ReceivingState::Lost if self.plan.id_count.is_some() => {
                self.heard(at, now_ms);
                return Again::Same;
            }
            ReceivingState::Lost => true,
            _ => false,
        };
        if over {
            self.drive_place(at, ReceivingEvent::LingerOver, now_ms);
            return Again::Over;
        }
        place.again = true;
        self.heard(at, now_ms);
        self.drive_place(at, ReceivingEvent::OfferRepeated, now_ms);
        Again::Same
    }

    /// Give the transfer what was `heard` opens a place, if it can be taken and there is one: it is taken,
    /// or held while the program judges it. Refused, for its cause, otherwise.
    #[inline(never)]
    fn open(&mut self, heard: &Heard<'_>) -> Result<(), Refusal> {
        // With no place there is never room, and a busy answer would have its sender ask again.
        if self.places.is_empty() {
            return Err(Refusal::Unsupported);
        }
        let message = &heard.message;
        let total = message.role(Role::Total);
        match total {
            Some(0) => return Err(Refusal::InvalidParameter),
            Some(total) if total > total_max(&self.plan, self.place_bytes) => {
                return Err(Refusal::InvalidSize)
            }
            _ => {}
        }
        let piece_bytes = self.piece_bytes_for(message)?;
        if total.is_some_and(|total| !self.counts(total, piece_bytes)) {
            return Err(Refusal::InvalidSize);
        }
        // A place whose transfer is over may be taken, and keeps that one's name: a late offer of
        // it is passed over (`offered_late`) and a late end answered as it ended.
        let (now_ms, options) = (heard.now_ms, &self.options);
        let is_free = |place: &PlaceSlot| place.state() == ReceivingState::Free;
        let mut places = self.places.iter();
        // One that owes a word is the last taken, as its words then need room.
        let free = places
            .position(|place| is_free(place) && place.owes.is_none())
            .or_else(|| self.places.iter().position(is_free));
        let gives_way = |place: &PlaceSlot| place.gives_way(now_ms, options, &self.plan);
        let at = free
            .or_else(|| self.places.iter().position(gives_way))
            .or_else(|| self.forgetting());
        // What opens with its first piece is not answered, so there is nothing to judge.
        let offered = message.class == Class::Offer;
        let decides = self.options.decides;
        let lease_ms = message.role(Role::LeaseMs).filter(|ms| *ms != 0);
        let lease_ms = lease_ms.unwrap_or(self.options.lease_ms);
        let at = at.ok_or(Refusal::Busy)?;
        if !self.hand_over(at) {
            return Err(Refusal::Busy);
        }
        let place = self.places.get_mut(at).ok_or(Refusal::Busy)?;
        if free.is_none() && is_asked_of(&self.plan, place.unfinished) {
            let own = place.remembered();
            let former = core::mem::replace(&mut place.former, own);
            let stays = |former: &Former| former.stays(now_ms, &self.options, &self.plan);
            if let Some(former) = former.filter(stays) {
                let until_ms = former.until_ms(&self.options);
                self.names_lost_until = self.names_lost_until.max(until_ms);
            }
        }
        place.numbers = message.numbers.of_transfer();
        place.numbers.set(Role::PieceBytes, piece_bytes);
        place.numbers.set(Role::LeaseMs, lease_ms);
        place.node = heard.from;
        place.opened = decides && !offered;
        let event = match decides && offered {
            true => ReceivingEvent::OfferAsked,
            false => ReceivingEvent::OfferTaken,
        };
        self.take(at, event, heard.now_ms);
        Ok(())
    }

    /// The place of a transfer that is over that is given away though the failure it remembers from
    /// before is still to be told apart, whose name is then lost: the one last heard longest ago.
    /// `None` where an end may be asked under that name, or none is over.
    #[inline(never)]
    fn forgetting(&self) -> Option<usize> {
        if !tells_the_rest(&self.plan) || self.plan.class(Class::End).is_some() {
            return None;
        }
        let over = |place: &PlaceSlot| {
            let state = place.state();
            matches!(state, ReceivingState::Returned | ReceivingState::Lost)
        };
        // What the program is still to be told of is said by the place alone.
        let said = |place: &PlaceSlot| !place.passed && !place.former.is_some_and(|f| f.passed);
        let places = self.places.iter().enumerate();
        places
            .filter(|(_, place)| over(place) && said(place))
            .min_by_key(|(_, place)| place.former.map_or(0, |former| former.heard_ms))
            .map(|(at, _)| at)
    }

    /// The program's word on the transfer offered that holds `place`: it is taken, or refused for
    /// its cause and the place is free again. `false` when no transfer there awaits the program's
    /// word: none is offered there, the program has said, or its time is over.
    #[inline(never)]
    pub fn admit(&mut self, place: usize, admission: Admission, now_ms: u64) -> bool {
        let Some(slot) = self.places.get_mut(place) else {
            return false;
        };
        if slot.state() != ReceivingState::Deciding {
            return false;
        }
        let event = match admission {
            Admission::Take => ReceivingEvent::OfferTaken,
            Admission::Refuse(refusal) => {
                slot.refusal = refusal;
                ReceivingEvent::OfferRefused
            }
        };
        self.drive_place(place, event, now_ms);
        true
    }

    /// How long the pieces of the transfer `message` offers are to be: the smaller of what it offers
    /// and what this side takes, when the answer says it; 0 when no message of the protocol says
    /// it. Refused for pieces of no bytes, and for longer ones than this side takes where the
    /// answer cannot say a shorter size.
    fn piece_bytes_for(&self, message: &Message<'_>) -> Result<u64, Refusal> {
        let takes = u64::try_from(self.piece_bytes.get()).unwrap_or(u64::MAX);
        let answer = self.plan.class(Class::Answer);
        let answers = answer.is_some_and(|row| row.roles.cell(Role::PieceBytes).is_some());
        let bounded = self.piece_bytes.get() != usize::MAX;
        match message.role(Role::PieceBytes) {
            Some(0) => Err(Refusal::InvalidParameter),
            Some(offered) if offered <= takes => Ok(offered),
            Some(_) if answers => Ok(takes),
            Some(_) => Err(Refusal::InvalidSize),
            None if answers && bounded => Ok(takes),
            None => Ok(0),
        }
    }

    /// Whether a piece's `index` counts every piece of a message of `total` bytes, in pieces of
    /// the size the protocol states or `agreed`; `true` where neither says a size yet.
    fn counts(&self, total: u64, agreed: u64) -> bool {
        let size = match (self.plan.piece_size, NonZeroU64::new(agreed)) {
            (Some(PieceSize::Bytes(bytes)), _) => bytes,
            (_, None) => return true,
            (_, Some(agreed)) => agreed,
        };
        let piece = self.plan.class(Class::Piece);
        let index = piece.and_then(|row| row.roles.cell(Role::Index));
        // The last piece's index: the pieces a message of `total` bytes takes, less one.
        index.is_none_or(|cell| total.saturating_sub(1) / size <= cell.max_value())
    }

    /// Give the place at `at` to the transfer its numbers are of, by `event`.
    fn take(&mut self, at: usize, event: ReceivingEvent, now_ms: u64) {
        self.drive_place(at, ReceivingEvent::LingerOver, now_ms);
        let Some(place) = self.places.get_mut(at) else {
            return;
        };
        place.again = false;
        place.renamed = false;
        place.unfinished = false;
        place.heard_ms = now_ms;
        place.empty();
        self.drive_place(at, event, now_ms);
    }

    /// The first piece of a transfer is `heard`, which the place at `at`, if one names the
    /// transfer, is past or was offered again: that place is at its first piece again, and where
    /// nothing is offered the piece opens a transfer no place names. The place it is to be joined
    /// in.
    // Out of line: once a transfer, where every piece passes its caller.
    #[inline(never)]
    fn begin(&mut self, at: Option<usize>, heard: &Heard<'_>) -> Option<usize> {
        let mut place = at;
        if let Some(at) = at {
            self.begin_again(at, heard.now_ms);
            place = self.place_of_piece(heard);
        }
        if place.is_none() && self.plan.class(Class::Offer).is_none() {
            // A place that named it was at a later message of the name already.
            if at.is_none() {
                if self.goes_on(heard) {
                    return None;
                }
                // It may be the rest of a message whose name is lost. Opened with it, that one
                // would be handed over whole without what came before.
                if heard.now_ms < self.names_lost_until {
                    self.pass_over(heard);
                    return None;
                }
            }
            // Nothing is answered, so a transfer that cannot be taken is passed over.
            if self.open(heard) == Err(Refusal::Busy) {
                self.pass_over(heard);
            }
            place = self.place_of_piece(heard);
        }
        place
    }

    /// Whether the piece `heard` is, by its name alone, one more of a message that is over and that a
    /// place remembers by its name: one that failed, or that none was free for. Opened with it, a
    /// message would be handed over whole without what came before.
    fn goes_on(&mut self, heard: &Heard<'_>) -> bool {
        if !tells_the_rest(&self.plan) {
            return false;
        }
        let (now_ms, options) = (heard.now_ms, &self.options);
        let of = |former: &&mut Former| {
            former.cut_short
                && former.remembers(now_ms, options)
                && former.numbers.same_transfer(&heard.message.numbers)
        };
        let formers = self.places.iter_mut();
        let former = formers.filter_map(|place| place.former.as_mut()).find(of);
        former.is_some_and(|former| {
            former.passed = is_last(&heard.message);
            former.cut_short = !former.passed;
            true
        })
    }

    /// The message the piece `heard` is of is taken by no place: where a message is told by its name
    /// alone, a place that has no failure to remember keeps it, as nothing in the pieces after it
    /// says that they are not the first, and the program is told of it at its last. With no such
    /// place the name is lost, and what is under no known name opens nothing while its rest may come.
    #[inline(never)]
    fn pass_over(&mut self, heard: &Heard<'_>) {
        if !tells_the_rest(&self.plan) {
            return;
        }
        let last = is_last(&heard.message);
        let (now_ms, options, plan) = (heard.now_ms, &self.options, &self.plan);
        let mut formers = self.places.iter_mut().map(|place| &mut place.former);
        let stays = |former: &Former| former.stays(now_ms, options, plan);
        let kept = formers.find(|former| !former.as_ref().is_some_and(stays));
        let mut numbers = heard.message.numbers.of_transfer();
        numbers.set(Role::LeaseMs, options.lease_ms);
        numbers.set(Role::Reason, 0);
        let name = Former {
            numbers,
            heard_ms: now_ms,
            word: EndWord::NotThere,
            why: Failure::Incomplete,
            cut_short: !last,
            passed: last,
        };
        match kept {
            Some(former) => *former = Some(name),
            None if last => self.message_lost(),
            None => {
                let until_ms = name.until_ms(options);
                self.names_lost_until = self.names_lost_until.max(until_ms);
            }
        }
    }

    /// Count a message passed over up to its last piece that no place could keep the name of to tell
    /// the program. The log tells of the first and of each doubling.
    #[cold]
    fn message_lost(&mut self) {
        self.messages_lost = self.messages_lost.saturating_add(1);
        if self.messages_lost.is_power_of_two() {
            wz_session_core::diag_warn!(
                "transfer: {} messages found no place and were passed over untold",
                self.messages_lost
            );
        }
    }

    /// The transfer of the place at `at` is at its first piece again.
    fn begin_again(&mut self, at: usize, now_ms: u64) {
        let offered = self.plan.class(Class::Offer).is_some();
        let Some(place) = self.places.get_mut(at) else {
            return;
        };
        match place.state() {
            ReceivingState::Receiving => {
                place.again = false;
                place.empty();
            }
            // Its bytes are the program's, and the piece is another message's.
            ReceivingState::Held
            | ReceivingState::Kept
            | ReceivingState::Judging
            | ReceivingState::Quiet
            | ReceivingState::EndAsked => place.renamed = true,
            ReceivingState::Lingering | ReceivingState::Returned if offered => {
                self.take(at, ReceivingEvent::OfferTaken, now_ms);
            }
            // A piece of a transfer that failed is late, whatever its place: joined, it would
            // revive a message its sender was told is not there. Another message under the id
            // comes with an offer, which frees the place. With no offer a first piece is all that
            // starts the next message, which cannot be told from a late one.
            ReceivingState::Lost if offered => {}
            ReceivingState::Lingering | ReceivingState::Returned | ReceivingState::Lost => {
                self.drive_place(at, ReceivingEvent::LingerOver, now_ms)
            }
            ReceivingState::Free | ReceivingState::Deciding | ReceivingState::Failed => {}
        }
    }

    /// A piece arrives.
    #[inline]
    pub(super) fn take_piece(&mut self, heard: &Heard<'_>) {
        let (message, now_ms) = (&heard.message, heard.now_ms);
        let offered = self.plan.class(Class::Offer).is_some();
        let arrival = self.plan.order == PieceOrder::Arrival;
        let mut at = self.place_of_piece(heard);
        // The rest of a failed message whose place another node's took under the same name.
        let place = at.and_then(|at| self.places.get(at));
        let another = place.is_some_and(|place| place.is_of_another(heard.from));
        let late = another && self.goes_on(heard);
        if late {
            at = None;
        }
        // A piece in arrival order says no place, so any may be a transfer's first.
        let last = is_last(message);
        let at_first = message.role(Role::Index).or(message.role(Role::Offset)) == Some(0);
        if !late && (arrival || at_first) {
            let under_way = at.and_then(|at| self.places.get(at)).is_some_and(|place| {
                // In arrival order a piece of a transfer under way is its next, not its first.
                // One of a transfer that failed is the rest of its message, until the last of it.
                let next = place.state() == ReceivingState::Receiving || place.is_cut_short();
                !place.again && (offered || arrival && next)
            });
            if !under_way {
                at = self.begin(at, heard);
            }
        }
        let Some((at, place)) = at.and_then(|at| Some((at, self.places.get_mut(at)?))) else {
            let former = self.heard_elsewhere(heard);
            // One word for all that comes between two puts: the sender needs no more of them.
            if let Some(former) = former.filter(|former| former.word == EndWord::NotThere) {
                if self.answers.is_none() {
                    self.say_of_former(heard, former, Class::Abort, Says::Nothing);
                }
            }
            return;
        };
        place.heard(now_ms, &self.options);
        let room = self
            .room
            .get_mut(at * self.place_bytes..)
            .unwrap_or_default();
        let room = room.get_mut(..self.place_bytes).unwrap_or_default();
        let joined = place.join(message, &self.plan, self.piece_bytes.get(), room);
        // The program was told of the failure, and may have been sent another message since, of
        // which this is the last: it is told again.
        let known = place.state() == ReceivingState::Lost;
        place.passed |= last && known && place.is_cut_short();
        place.unfinished = tells_the_rest(&self.plan) && !last && joined != Joined::Whole;
        match joined {
            // A piece of a transfer this side gave up: its sender did not hear so.
            Joined::Nothing if place.gave_up() => self.owe(at, Word::Abort),
            Joined::Nothing => {}
            Joined::Part => {
                let before = place.state();
                let asked = place.receiving.drive(ReceivingEvent::PieceTaken);
                // What every piece asks for is done here, as `follow` does it.
                if place.state() == before && asked.is_only(Receiving::COUNT_TIME) {
                    let wait = place.silent_ms();
                    place.due = wait.map(|ms| now_ms.saturating_add(ms));
                } else {
                    self.follow(at, before, asked, now_ms);
                }
            }
            Joined::Whole => self.whole_taken(at, now_ms),
            Joined::Wrong => self.broken(at, Failure::Broken, now_ms),
        }
    }

    /// The piece that has just come to the place at `at` is the last its message lacked.
    #[inline(never)]
    fn whole_taken(&mut self, at: usize, now_ms: u64) {
        // An offer heard before the message was whole was of it; one heard after is another's
        // under the id (`offered_since_whole`).
        if let Some(place) = self.places.get_mut(at) {
            place.again = false;
        }
        let event = match self.options.judges {
            true => ReceivingEvent::MessageAsked,
            false => ReceivingEvent::MessageWhole,
        };
        self.drive_place(at, event, now_ms);
    }

    /// A piece says the message of the place at `at` cannot become whole, which is `why`.
    #[inline(never)]
    fn broken(&mut self, at: usize, why: Failure, now_ms: u64) {
        let reason = self.plan.reason(AbortReason::Broken).unwrap_or(0);
        self.fail(at, ReceivingEvent::PieceWrong, why, reason, now_ms);
    }

    /// What was `heard` is of no transfer a place names: of one whose place another message took,
    /// or one a place remembers since it was given to another, if it is one's. That one, when a
    /// place remembers it.
    #[inline(never)]
    fn heard_elsewhere(&mut self, heard: &Heard<'_>) -> Option<Former> {
        if let Some(at) = self.place_of(&heard.message, true) {
            self.heard(at, heard.now_ms);
        }
        self.former_heard(heard)
    }

    /// A sender says it has sent every piece, and asks whether the message is there.
    pub(super) fn asked_for_end(&mut self, heard: &Heard<'_>) {
        let (message, now_ms) = (&heard.message, heard.now_ms);
        if let Some(at) = self.place_of(message, false) {
            self.heard(at, now_ms);
            // The end may be another message's under the id, overtaking its first piece: the
            // sender asks again, and by then a piece has said which. An offer of the message held
            // that is late past all its pieces costs its sender the word on it.
            if !self.offered_since_whole(at) {
                self.fail(at, ReceivingEvent::EndAsked, Failure::Incomplete, 0, now_ms);
            }
            return;
        }
        if !self.is_addressed(message) {
            return;
        }
        let (says, moved) = match self.place_of(message, true) {
            // Under the name of the message a place holds, whose pieces were another's and were
            // not kept: that one is not there.
            Some(at) => {
                self.heard(at, now_ms);
                (Says::NotHeld, 0)
            }
            None => match self.former_heard(heard) {
                Some(former) => {
                    let says = match former.word {
                        EndWord::There => Says::Accepted,
                        EndWord::NotThere => Says::NotHeld,
                    };
                    return self.say_of_former(heard, former, Class::EndAnswer, says);
                }
                // A transfer this side has let go of, or never held: there is nothing more to say
                // of it, so its sender may end it as done.
                None => (Says::Accepted, message.numbers.or_zero(Role::Moved)),
            },
        };
        self.say_to(heard, Class::EndAnswer, says, moved);
    }

    /// Whether the place at `at` holds or remembers a message whole and its id was offered again
    /// since, by a sender made again whose quiet time ended while the program held the message.
    fn offered_since_whole(&self, at: usize) -> bool {
        self.places.get(at).is_some_and(|place| {
            let state = place.state();
            let whole = holding_of(state).is_some() || end_word_of(state) == Some(EndWord::There);
            place.again && whole
        })
    }

    /// A sender gives a transfer up.
    pub(super) fn sender_aborted(&mut self, heard: &Heard<'_>) {
        let message = &heard.message;
        let Some(at) = self.place_of(message, false) else {
            let former = self.heard_elsewhere(heard);
            if !self.is_addressed(message) {
                return;
            }
            let (class, says) = (Class::AbortAnswer, Says::Accepted);
            return match former {
                Some(former) => self.say_of_former(heard, former, class, says),
                None => self.say_to(heard, class, says, 0),
            };
        };
        if let Some(place) = self.places.get_mut(at) {
            let sender = message.numbers.or_zero(Role::Sender);
            let by = given_up_by(message, sender);
            place.numbers.set(Role::Initiator, by);
            if place.state() == ReceivingState::Receiving {
                place.said = message.role(Role::Reason);
            }
        }
        let event = ReceivingEvent::SenderAborted;
        self.fail(at, event, Failure::Aborted, 0, heard.now_ms);
    }

    /// A message for this node written in another version of the protocol: a piece gives its
    /// transfer up, for the reason `broken`; any other, an offer too, is passed over.
    pub(super) fn other_version(&mut self, heard: &Heard<'_>) {
        if heard.message.class != Class::Piece {
            return;
        }
        if let Some(at) = self.place_of(&heard.message, false) {
            self.broken(at, Failure::Version, heard.now_ms);
        }
    }

    /// No link reaches `node` any more: every transfer received from it fails at once. `false` when
    /// none was being received from it.
    pub(super) fn senders_gone(&mut self, node: Node, now_ms: u64) -> bool {
        let reason = self.plan.reason(AbortReason::Gone).unwrap_or(0);
        let mut any = false;
        for at in 0..self.places.len() {
            let of_node = |place: &&PlaceSlot| place.node == Some(node);
            let event = match self.places.get(at).filter(of_node).map(PlaceSlot::state) {
                // A transfer the program still judges is over as if its sender gave it up.
                Some(ReceivingState::Deciding) => ReceivingEvent::SenderAborted,
                // Its sender may hear the abort again once a link reaches it, and nothing waits on
                // that.
                Some(ReceivingState::Receiving) => ReceivingEvent::ReceiverCancelled,
                _ => continue,
            };
            self.fail(at, event, Failure::Gone, reason, now_ms);
            any = true;
        }
        any
    }

    /// What the place at `at` waits for is over, or not.
    pub(super) fn place_due(&mut self, at: usize, now_ms: u64) {
        let lease = self.plan.reason(AbortReason::Lease).unwrap_or(0);
        let due = |place: &&mut PlaceSlot| place.due.is_some_and(|due| due <= now_ms);
        let Some(place) = self.places.get_mut(at).filter(due) else {
            return;
        };
        let event = match clock_of(place.state()) {
            // The receiver is there and cannot say: busy, so the sender asks again.
            Some(Clock::Decision) => {
                place.refusal = Refusal::Busy;
                ReceivingEvent::DecisionOver
            }
            Some(Clock::Lease) => {
                place.fails_for(Failure::Lease, lease);
                ReceivingEvent::LeaseOver
            }
            // A message the program said nothing of is not received: given up for its lease.
            Some(Clock::Judgement) => {
                place.fails_for(Failure::Lease, lease);
                ReceivingEvent::JudgeOver
            }
            Some(Clock::Linger) => ReceivingEvent::LingerOver,
            None => return,
        };
        self.drive_place(at, event, now_ms);
    }

    /// What the program is to be told of the place at `at` ([`PlaceSlot::tells`]).
    #[inline(never)]
    pub(super) fn place_event(&mut self, at: usize) -> Option<Event> {
        let place = self.places.get_mut(at)?;
        let offer = offer_of(&place.numbers);
        // Nothing of a message passed over is kept, so none of its bytes have arrived.
        let passed_over = |offer, why| Event::Failed {
            offer,
            why,
            reason: None,
            bytes: 0,
        };
        if place.passed {
            place.passed = false;
            return Some(passed_over(offer, place.why));
        }
        if let Some(former) = place.former.as_mut().filter(|former| former.passed) {
            former.passed = false;
            return Some(passed_over(offer_of(&former.numbers), former.why));
        }
        if place.opened {
            place.opened = false;
            return Some(Event::Offered {
                place: at,
                offer,
                asks: false,
            });
        }
        match place.state() {
            ReceivingState::Deciding => {
                place.told = true;
                Some(Event::Offered {
                    place: at,
                    offer,
                    asks: true,
                })
            }
            ReceivingState::Failed => {
                let event = Event::Failed {
                    offer,
                    why: place.why,
                    reason: place.said,
                    bytes: place.arrived.bytes() as u64,
                };
                // It is remembered for as long as one returned is, from the last word heard.
                let (heard_ms, lingers) = (place.heard_ms, place.linger_ms(&self.options));
                self.drive_place(at, ReceivingEvent::FailureTold, heard_ms);
                if lingers == 0 {
                    self.drive_place(at, ReceivingEvent::LingerOver, heard_ms);
                }
                Some(event)
            }
            state => {
                place.told = true;
                Some(Event::Received {
                    place: at,
                    offer,
                    asks: holding_of(state)? == Holding::Judged,
                })
            }
        }
    }

    /// The bytes of the message received whole in `place`, until it is given back.
    pub fn whole(&self, place: usize) -> Option<&[u8]> {
        let slot = self.places.get(place)?;
        holding_of(slot.state())?;
        let len = usize::try_from(slot.total?).ok()?;
        self.room.get(place * self.place_bytes..)?.get(..len)
    }

    /// Give back the message received whole in `place`. `false` when there is none, or the program
    /// has still to judge it.
    #[inline(never)]
    pub fn give_back(&mut self, place: usize, now_ms: u64) -> bool {
        let Some(slot) = self.places.get(place) else {
            return false;
        };
        if holding_of(slot.state()) != Some(Holding::Kept) {
            return false;
        }
        // A place renamed lingers too: the transfer that took its name is not there, and is
        // answered so while it lingers rather than as a stranger.
        let lingers = slot.linger_ms(&self.options);
        self.drive_place(place, ReceivingEvent::MessageReturned, now_ms);
        if lingers == 0 {
            self.drive_place(place, ReceivingEvent::LingerOver, now_ms);
        }
        true
    }

    /// The program's word, at `now_ms`, on the message received whole in `place` that it judges:
    /// kept, its sender is told it is there when it asked; rejected, it is given up as a failure
    /// and its sender told the reason.
    #[inline(never)]
    pub fn judge(&mut self, place: usize, verdict: Verdict, now_ms: u64) -> Result<(), Unjudged> {
        let Some(slot) = self.places.get(place) else {
            return Err(Unjudged::NotJudging);
        };
        if holding_of(slot.state()) != Some(Holding::Judged) {
            return Err(Unjudged::NotJudging);
        }
        let event = match verdict {
            Verdict::Keep => ReceivingEvent::MessageJudged,
            Verdict::Reject(reason) => {
                let abort = self.plan.class(Class::Abort);
                let cell = abort.and_then(|row| row.roles.cell(Role::Reason));
                if cell.is_some_and(|cell| !cell.holds(reason)) {
                    return Err(Unjudged::Unwritable);
                }
                if let Some(slot) = self.places.get_mut(place) {
                    slot.fails_for(Failure::Rejected, reason);
                }
                ReceivingEvent::MessageRejected
            }
        };
        self.drive_place(place, event, now_ms);
        Ok(())
    }

    /// Give up the message being received in the transfer `id` of `sender`, telling it `reason`.
    /// `false` when none is.
    #[inline(never)]
    pub fn cancel_received(
        &mut self,
        id: u64,
        sender: Option<u64>,
        reason: u64,
        now_ms: u64,
    ) -> bool {
        let mut called = Numbers::NONE;
        called.set(Role::Id, id);
        if let Some(sender) = sender {
            called.set(Role::Sender, sender);
        }
        let is = |p: &PlaceSlot| p.names(&called) && p.state() == ReceivingState::Receiving;
        let Some(at) = self.places.iter().position(is) else {
            return false;
        };
        let event = ReceivingEvent::ReceiverCancelled;
        self.fail(at, event, Failure::Cancelled, reason, now_ms);
        true
    }
}

/// What a transfer offered is to the place that names it.
enum Again {
    /// The one it has.
    Same,
    /// Another, while it is taken by that one.
    Other,
    /// Another, and it is free.
    Over,
}

/// What joining a piece did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Joined {
    /// Nothing: the place holds it already, or takes none now.
    Nothing,
    /// It is part of the message.
    Part,
    /// It was the last part missing.
    Whole,
    /// The message cannot become whole.
    Wrong,
}

// What a duty of the place's machine is done with is read from the state the place is in when it
// is done: one table for each duty that means more than one thing, with no state left out, so a
// state added to the machine is a table to fill in.

/// What an offer is answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OfferWord {
    /// The transfer is taken.
    Taken,
    /// It is refused for the cause the place keeps.
    Refused,
}

/// What `answer_offer` answers in `state`; `None` where it means nothing.
pub(super) const fn offer_word_of(state: ReceivingState) -> Option<OfferWord> {
    match state {
        ReceivingState::Free => Some(OfferWord::Refused),
        ReceivingState::Receiving
        | ReceivingState::Held
        | ReceivingState::Kept
        | ReceivingState::Judging
        | ReceivingState::Quiet
        | ReceivingState::EndAsked
        | ReceivingState::Lingering
        | ReceivingState::Returned => Some(OfferWord::Taken),
        ReceivingState::Deciding | ReceivingState::Failed | ReceivingState::Lost => None,
    }
}

/// The time a place waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clock {
    /// The program's time to judge the transfer offered.
    Decision,
    /// The time the transfer may be silent.
    Lease,
    /// The program's time to judge the message received whole.
    Judgement,
    /// The time the place still names a transfer that is over.
    Linger,
}

/// What `count_time` counts in `state`; `None` where it means nothing.
#[inline]
pub(super) const fn clock_of(state: ReceivingState) -> Option<Clock> {
    match state {
        ReceivingState::Deciding => Some(Clock::Decision),
        ReceivingState::Receiving => Some(Clock::Lease),
        ReceivingState::Judging | ReceivingState::Quiet | ReceivingState::EndAsked => {
            Some(Clock::Judgement)
        }
        ReceivingState::Lingering | ReceivingState::Returned | ReceivingState::Lost => {
            Some(Clock::Linger)
        }
        ReceivingState::Free
        | ReceivingState::Held
        | ReceivingState::Kept
        | ReceivingState::Failed => None,
    }
}

/// What the program is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Told {
    /// A transfer offered, to judge.
    Offer,
    /// The message, whole.
    Message,
    /// That the transfer failed.
    Failure,
}

/// What `tell_program` tells in `state`; `None` where it means nothing.
pub(super) const fn told_of(state: ReceivingState) -> Option<Told> {
    match state {
        ReceivingState::Deciding => Some(Told::Offer),
        ReceivingState::Held
        | ReceivingState::Kept
        | ReceivingState::Judging
        | ReceivingState::Quiet
        | ReceivingState::EndAsked => Some(Told::Message),
        ReceivingState::Failed => Some(Told::Failure),
        ReceivingState::Free
        | ReceivingState::Receiving
        | ReceivingState::Lingering
        | ReceivingState::Returned
        | ReceivingState::Lost => None,
    }
}

/// What the word on the end of a transfer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndWord {
    /// The message is there.
    There,
    /// It is not.
    NotThere,
}

/// What `answer_end` answers in `state`; `None` where it means nothing.
pub(super) const fn end_word_of(state: ReceivingState) -> Option<EndWord> {
    match state {
        ReceivingState::Held
        | ReceivingState::Kept
        | ReceivingState::Lingering
        | ReceivingState::Returned => Some(EndWord::There),
        ReceivingState::Failed | ReceivingState::Lost => Some(EndWord::NotThere),
        // Not yet there: the question is kept in the state, and answered once the program takes it.
        ReceivingState::Free
        | ReceivingState::Deciding
        | ReceivingState::Receiving
        | ReceivingState::Judging
        | ReceivingState::Quiet
        | ReceivingState::EndAsked => None,
    }
}

/// Where a message received whole stands with the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holding {
    /// The program holds it, and gives it back when it is done.
    Kept,
    /// The program judges whether it takes it.
    Judged,
}

/// Where the message of a place in `state` stands with the program; `None` where there is none.
/// A state with children stands as the one it enters first, as the machine is never in it alone.
#[inline]
pub(super) const fn holding_of(state: ReceivingState) -> Option<Holding> {
    match state {
        ReceivingState::Held | ReceivingState::Kept => Some(Holding::Kept),
        ReceivingState::Judging | ReceivingState::Quiet | ReceivingState::EndAsked => {
            Some(Holding::Judged)
        }
        ReceivingState::Free
        | ReceivingState::Deciding
        | ReceivingState::Receiving
        | ReceivingState::Lingering
        | ReceivingState::Returned
        | ReceivingState::Lost
        | ReceivingState::Failed => None,
    }
}
