// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages an endpoint receives: the places they are joined in, and what is answered.

use core::num::NonZeroU64;

use wz_session_core::duty_outbox::Duties;
use wz_session_core::transfer_procedure::{Receiving, ReceivingEvent, ReceivingState};

use super::runs::{Added, Runs};
use super::{
    Admission, Endpoint, Event, Node, Offer, Options, Refusal, Slots, Unjudged, Verdict, Written,
};
use crate::transfer_message::{
    self, AbortReason, Class, Cut, Message, NoPlace, Numbers, OfferResult, PieceOrder, PieceSize,
    Role, To,
};

/// The most replies awaiting their turn to be put: one more is not said, and is asked for again.
pub(super) const REPLIES: usize = 8;

/// A message an endpoint answers with, or turns a receiver away with, of no row of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reply {
    class: Class,
    /// The node it is put to, where the program knows it.
    node: Option<Node>,
    numbers: Numbers,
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

/// What a transfer is received on.
#[derive(Debug, Clone, Copy)]
struct Terms {
    offer: Offer,
    /// The node that offered it.
    node: Option<Node>,
    /// How long its pieces are, as this side answered; 0 when the protocol says none.
    piece_bytes: u64,
    /// How long it may be silent; 0 for ever.
    lease_ms: u64,
}

impl Terms {
    /// How long it may be silent, when that is bounded.
    #[inline]
    fn silent_ms(&self) -> Option<u64> {
        Some(self.lease_ms).filter(|ms| *ms != 0)
    }

    /// How long a place still names the transfer once it is over, since the last message of it
    /// heard: what the transfer's lease holds its sender's asking and a message's way to, or the
    /// node's own time where that is longer.
    #[inline]
    const fn linger_ms(&self, options: &Options) -> u64 {
        let quiet = self.lease_ms.saturating_mul(2);
        if quiet > options.linger_ms {
            quiet
        } else {
            options.linger_ms
        }
    }
}

/// A place a message is received in.
pub struct PlaceSlot {
    receiving: Receiving,
    /// The transfer it names.
    terms: Terms,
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
    /// The reason this side gives it up for.
    reason: u64,
    /// The reason its sender gave it up for.
    said: Option<u64>,
    /// When a word of its transfer was last heard. A place lingers from then, not from when it
    /// came to linger: no word of the transfer is on its way longer than the lease after it, by
    /// which the time a sender made again keeps quiet is reckoned.
    heard_ms: u64,
    /// The transfer the place remembered there when it was given to another, and until when an
    /// offer of it may still come: one sent before its first piece, late, which opens nothing.
    former: Option<(Offer, u64)>,
    /// Whether the program was told of what it holds.
    told: bool,
    /// Whether the program is still to be told of a transfer that opened with its first piece.
    opened: bool,
    /// What a transfer the program judged is answered when it is not taken.
    refusal: Refusal,
}

impl PlaceSlot {
    pub(super) fn new() -> Self {
        let (receiving, _) = Receiving::new();
        Self {
            receiving,
            terms: Terms {
                offer: Offer {
                    id: 0,
                    sender: None,
                    target: None,
                    key: None,
                    total: None,
                },
                node: None,
                piece_bytes: 0,
                lease_ms: 0,
            },
            again: false,
            renamed: false,
            total: None,
            first: None,
            arrived: Runs::NONE,
            due: None,
            why: Failure::Broken,
            reason: 0,
            said: None,
            heard_ms: 0,
            former: None,
            told: false,
            opened: false,
            refusal: Refusal::Busy,
        }
    }

    /// Nothing of its message has arrived.
    fn empty(&mut self) {
        self.total = self.terms.offer.total;
        self.first = None;
        self.arrived = Runs::NONE;
        self.reason = 0;
        self.said = None;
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

    /// Whether its terms are those of that transfer, the place renamed or not.
    #[inline]
    fn named(&self, called: &Numbers) -> bool {
        self.state() != ReceivingState::Free && self.terms.offer.is(called)
    }
}

impl Offer {
    /// Whether it offers the transfer `called` states the numbers of: an id none states is 0, and
    /// any other number one side does not state tells nothing apart.
    #[inline]
    fn is(&self, called: &Numbers) -> bool {
        let same = |one: Option<u64>, role: Role| match (one, called.get(role)) {
            (Some(one), Some(other)) => one == other,
            _ => true,
        };
        self.id == called.or_zero(Role::Id)
            && same(self.sender, Role::Sender)
            && same(self.target, Role::Target)
            && same(self.key, Role::Key)
    }
}

/// The transfer `message` is of.
fn offer_of(message: &Message<'_>) -> Offer {
    Offer {
        id: message.numbers.or_zero(Role::Id),
        sender: message.role(Role::Sender),
        target: message.role(Role::Target),
        key: message.role(Role::Key),
        total: message.role(Role::Total),
    }
}

impl Endpoint<'_, '_> {
    /// Put a message of `class` with `numbers`, to `node`, behind the other replies, when there is
    /// room.
    // Out of line: three answers queue a reply, and each inlined copy carried the search of the
    // slots and the move of the whole reply into one.
    #[inline(never)]
    pub(super) fn reply(&mut self, class: Class, node: Option<Node>, mut numbers: Numbers) {
        if self.plan.class(class).is_none() {
            return;
        }
        numbers.set(Role::Version, self.plan.version.unwrap_or(0));
        numbers.set(Role::Initiator, self.options.me);
        if let Some(slot) = self.replies.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(Reply {
                class,
                node,
                numbers,
            });
        }
    }

    /// The first reply was put, or cannot be: the ones behind it move up.
    #[inline(never)]
    pub(super) fn replied(&mut self) {
        let [first, rest @ ..] = &mut self.replies;
        *first = None;
        let mut free = first;
        for slot in rest {
            let Some(reply) = slot.take() else {
                return;
            };
            *free = Some(reply);
            free = slot;
        }
    }

    /// Write the first reply.
    #[inline(never)]
    pub(super) fn write_reply(&self, out: &mut [u8]) -> Option<Written> {
        let reply = self.replies[0].as_ref()?;
        let len = transfer_message::write(&self.plan, reply.class, &reply.numbers, out)?;
        Some((reply.class, reply.node, len))
    }

    /// Say `class` with `result` about the transfer the place at `at` names, and what is asked of
    /// its sender where that is for `refused`.
    // Out of line: a place's machine asks for five replies, and each inlined copy carried the
    // reading of the place's terms and the moves of the reply.
    #[inline(never)]
    fn say_of(&mut self, at: usize, class: Class, result: u64, refused: Option<Refusal>) {
        let Some(place) = self.places.held(at) else {
            return;
        };
        let mut numbers = self.answer(&place.terms.offer, result, refused);
        numbers.set(Role::PieceBytes, place.terms.piece_bytes);
        numbers.set(Role::LeaseMs, place.terms.lease_ms);
        numbers.set(Role::Moved, place.arrived.bytes() as u64);
        numbers.set(Role::Reason, place.reason);
        let node = place.terms.node;
        self.reply(class, node, numbers);
    }

    /// Say `class` with `result` to `message`, whose transfer no place names, and what is asked of
    /// its sender where that is for `refused`; `moved` is how many bytes are said to have come.
    // Out of line: four handlers answer so, and each inlined copy carried the reading of the
    // transfer's numbers and the moves of the reply.
    #[inline(never)]
    fn say_to(
        &mut self,
        message: &Message<'_>,
        from: Option<Node>,
        class: Class,
        result: u64,
        refused: Option<Refusal>,
        moved: u64,
    ) {
        let mut numbers = self.answer(&offer_of(message), result, refused);
        numbers.set(Role::Moved, moved);
        self.reply(class, from, numbers);
    }

    /// The numbers of this node's answer to the transfer `offer`: `result`, and what is asked of
    /// its sender where that is for `refused`.
    fn answer(&self, offer: &Offer, result: u64, refused: Option<Refusal>) -> Numbers {
        let mut numbers = Numbers::NONE;
        numbers.set(Role::Id, offer.id);
        numbers.set(Role::Target, offer.target.unwrap_or(0));
        numbers.set(Role::Key, offer.key.unwrap_or(0));
        numbers.set(Role::Sender, offer.sender.unwrap_or(0));
        numbers.set(Role::Receiver, self.options.me);
        numbers.set(Role::Result, result);
        numbers.set(Role::Room, self.room_said(refused));
        numbers.set(Role::RetryMs, self.retry_said(refused));
        numbers
    }

    /// The bytes of a message there is room for, as a reply says it: those of a place, or what a
    /// refusal for want of room told.
    fn room_said(&self, refused: Option<Refusal>) -> u64 {
        match refused {
            Some(Refusal::NoRoom { room }) => room,
            _ => self.place_bytes as u64,
        }
    }

    /// When a transfer refused may be offered again, as its reply says it; 0 for one not refused.
    fn retry_said(&self, refused: Option<Refusal>) -> u64 {
        refused.map_or(0, |_| self.options.retry_min_ms)
    }

    /// Whether `message` is to this node and to no other, so that it is the one to answer.
    fn is_addressed(&self, message: &Message<'_>) -> bool {
        let row = self.plan.class(message.class);
        message.role(Role::Receiver).is_some() || row.is_some_and(|row| row.to == To::Node)
    }

    /// The place renamed by the pieces of another message that holds `message`'s name.
    fn renamed_place_of(&self, message: &Message<'_>) -> Option<usize> {
        self.place_called(message, true)
    }

    /// The place that names the transfer `message` is of.
    #[inline]
    fn place_of(&self, message: &Message<'_>) -> Option<usize> {
        self.place_called(message, false)
    }

    /// The place whose terms are those of the transfer `message` is of, `renamed` or not.
    #[inline]
    fn place_called(&self, message: &Message<'_>, renamed: bool) -> Option<usize> {
        let is = |slot: &Option<PlaceSlot>| {
            slot.as_ref()
                .is_some_and(|place| place.renamed == renamed && place.named(&message.numbers))
        };
        self.places.iter().position(is)
    }

    /// A message of the transfer the place at `at` names was heard: a place that lingers counts
    /// its time again from now, as the transfer's sender is still there to ask.
    #[inline]
    fn heard(&mut self, at: usize, now_ms: u64) {
        let Some(place) = self.places.held_mut(at) else {
            return;
        };
        place.heard_ms = place.heard_ms.max(now_ms);
        if clock_of(place.state()) == Some(Clock::Linger) {
            let linger_ms = place.terms.linger_ms(&self.options);
            place.due = Some(place.heard_ms.saturating_add(linger_ms));
        }
    }

    /// Tell the machine of the place at `at` that `event` happened, and do what it asks for.
    fn drive_place(&mut self, at: usize, event: ReceivingEvent, now_ms: u64) {
        let Some(place) = self.places.held_mut(at) else {
            return;
        };
        let before = place.state();
        let asked = place.receiving.drive(event);
        self.follow(at, before, asked, now_ms);
    }

    /// The piece that has just come to the place at `at` is not its message's last.
    #[inline]
    fn part_taken(&mut self, at: usize, now_ms: u64) {
        let Some(place) = self.places.held_mut(at) else {
            return;
        };
        let before = place.state();
        let asked = place.receiving.drive(ReceivingEvent::PieceTaken);
        // What every piece asks for is done here, as `follow` does it.
        if place.state() == ReceivingState::Receiving && asked.is_only(Receiving::COUNT_TIME) {
            let wait = place.terms.silent_ms();
            place.due = wait.map(|ms| now_ms.saturating_add(ms));
        } else {
            self.follow(at, before, asked, now_ms);
        }
    }

    /// Do what the machine of the place at `at`, which was in `before`, asked for.
    #[inline(never)]
    fn follow(&mut self, at: usize, before: ReceivingState, asked: Duties, now_ms: u64) {
        let Some(place) = self.places.held_mut(at) else {
            return;
        };
        let state = place.state();
        // The time counted is its state's clock's: a move that keeps the clock keeps the time.
        if clock_of(state) != clock_of(before) || asked.has(Receiving::COUNT_TIME) {
            place.due = None;
        }
        if asked.has(Receiving::COUNT_TIME) {
            let (from, wait) = match clock_of(state) {
                Some(Clock::Decision) => (now_ms, Some(self.options.decide_ms)),
                Some(Clock::Judgement) => (now_ms, Some(self.options.judge_ms)),
                Some(Clock::Lease) => (now_ms, place.terms.silent_ms()),
                Some(Clock::Linger) => (place.heard_ms, Some(place.terms.linger_ms(&self.options))),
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
        let accepted = self.plan.result(OfferResult::Accepted).unwrap_or(0);
        if asked.has(Receiving::ANSWER_OFFER) {
            match offer_word_of(state) {
                Some(OfferWord::Taken) => self.say_of(at, Class::Answer, accepted, None),
                Some(OfferWord::Refused) => self.answer_refusal(at),
                None => {}
            }
        }
        if asked.has(Receiving::ANSWER_END) {
            let result = match end_word_of(state) {
                Some(EndWord::There) => Some(accepted),
                Some(EndWord::NotThere) => self.plan.result(OfferResult::NotHeld),
                None => None,
            };
            if let Some(result) = result {
                self.say_of(at, Class::EndAnswer, result, None);
            }
        }
        for (duty, class, result) in [
            (Receiving::ANSWER_ABORT, Class::AbortAnswer, accepted),
            (Receiving::SEND_ABORT, Class::Abort, 0),
        ] {
            if asked.has(duty) {
                self.say_of(at, class, result, None);
            }
        }
    }

    /// Answer the transfer of the place at `at` with the result of its refusal; nothing where the
    /// protocol does not name that result.
    fn answer_refusal(&mut self, at: usize) {
        let Some(place) = self.places.held(at) else {
            return;
        };
        let refusal = place.refusal;
        if let Some(result) = self.plan.result(refusal.result()) {
            self.say_of(at, Class::Answer, result, Some(refusal));
        }
    }

    /// End the transfer of the place at `at` by `event`, for `why` and, to its sender, `reason`.
    // Out of line: seven handlers end a transfer so.
    #[inline(never)]
    fn fail(&mut self, at: usize, event: ReceivingEvent, why: Failure, reason: u64, now_ms: u64) {
        let Some(place) = self.places.held_mut(at) else {
            return;
        };
        if place.state() == ReceivingState::Receiving {
            place.why = why;
            place.reason = reason;
        }
        self.drive_place(at, event, now_ms);
    }

    /// A sender offers a transfer.
    pub(super) fn offered(&mut self, message: &Message<'_>, from: Option<Node>, now_ms: u64) {
        let offer = offer_of(message);
        let refused = match self.place_of(message) {
            Some(at) => match self.offered_again(at, &offer, now_ms) {
                Again::Same => return,
                Again::Other => Err(Refusal::Busy),
                Again::Over => self.open(offer, message, from, now_ms),
            },
            None if self.offered_late(message, now_ms) => return,
            None => self.open(offer, message, from, now_ms),
        };
        let Err(refusal) = refused else {
            return;
        };
        if let Some(result) = self.plan.result(refusal.result()) {
            self.say_to(message, from, Class::Answer, result, Some(refusal), 0);
        }
    }

    /// Whether `message` offers a transfer a place remembered there when it was given to another,
    /// within a lease of its last word heard: an offer of it sent before its first piece, late.
    /// Given a place, it would open a message the program has had, and its end be answered not
    /// there. A protocol with no id cannot tell it from the next message, and passes none over.
    fn offered_late(&self, message: &Message<'_>, now_ms: u64) -> bool {
        if self.plan.id_count.is_none() {
            return false;
        }
        let late = |(offer, until): (Offer, u64)| now_ms < until && offer.is(&message.numbers);
        self.places
            .iter()
            .flatten()
            .any(|place| place.former.is_some_and(late))
    }

    /// A transfer offered is named by the place at `at` already.
    fn offered_again(&mut self, at: usize, offer: &Offer, now_ms: u64) -> Again {
        let Some(place) = self.places.held_mut(at) else {
            return Again::Over;
        };
        let same = place.terms.offer == *offer;
        let held = holding_of(place.state()).is_some();
        match place.state() {
            // What is answered is the program's, and it has not said.
            ReceivingState::Deciding if same => return Again::Same,
            ReceivingState::Deciding => return Again::Other,
            // What has no id and is whole is not what is offered now.
            _ if held && (!same || self.plan.id_count.is_none()) => return Again::Other,
            ReceivingState::Receiving if !same => return Again::Other,
            ReceivingState::Returned if !same || self.plan.id_count.is_none() => {
                self.drive_place(at, ReceivingEvent::LingerOver, now_ms);
                return Again::Over;
            }
            // An offer under the id of a transfer that failed is late while the place lingers: the
            // sender takes the id up again only after it, by its quiet time. Answered, it would
            // start the failed message again under a sender that was told it is not there.
            ReceivingState::Lost if self.plan.id_count.is_some() => {
                self.heard(at, now_ms);
                return Again::Same;
            }
            ReceivingState::Lost => {
                self.drive_place(at, ReceivingEvent::LingerOver, now_ms);
                return Again::Over;
            }
            _ => {}
        }
        place.again = true;
        self.heard(at, now_ms);
        self.drive_place(at, ReceivingEvent::OfferRepeated, now_ms);
        Again::Same
    }

    /// Give the transfer `message` opens a place, if it can be taken and there is one: it is taken,
    /// or held while the program judges it. Refused, for its cause, otherwise.
    #[inline(never)]
    fn open(
        &mut self,
        offer: Offer,
        message: &Message<'_>,
        from: Option<Node>,
        now_ms: u64,
    ) -> Result<(), Refusal> {
        let cut = self.cut(None, None, 0, 0);
        match offer.total.and_then(|total| cut.bad_total(total)) {
            Some(NoPlace::EmptyTotal) => return Err(Refusal::InvalidParameter),
            Some(_) => return Err(Refusal::InvalidSize),
            None => {}
        }
        let piece_bytes = self.piece_bytes_for(message)?;
        if offer
            .total
            .is_some_and(|total| !self.counts(total, piece_bytes))
        {
            return Err(Refusal::InvalidSize);
        }
        // A place that remembers a message there may be taken: a late end of it, once forgotten,
        // is answered done as it was, and a late offer of it is passed over (`offered_late`).
        // One that remembers a message not held is kept until it stops lingering, or that end
        // would be answered done too.
        let gives_way = |slot: &Option<PlaceSlot>| {
            slot.as_ref()
                .is_some_and(|place| place.state() == ReceivingState::Returned && !place.renamed)
        };
        let free = self.place_in(ReceivingState::Free);
        let at = free.or_else(|| self.places.iter().position(gives_way));
        let at = at.ok_or(Refusal::Busy)?;
        let former = match free {
            Some(_) => None,
            None => self.places.held(at).map(|place| {
                let until = place.heard_ms.saturating_add(place.terms.lease_ms);
                (place.terms.offer, until)
            }),
        };
        let lease_ms = message.role(Role::LeaseMs).filter(|ms| *ms != 0);
        let terms = Terms {
            offer,
            node: from,
            piece_bytes,
            lease_ms: lease_ms.unwrap_or(self.options.lease_ms),
        };
        // What opens with its first piece is not answered, so there is nothing to judge.
        let offered = message.class == Class::Offer;
        let event = match self.options.decides && offered {
            true => ReceivingEvent::OfferAsked,
            false => ReceivingEvent::OfferTaken,
        };
        self.take(at, terms, event, now_ms);
        if let Some(place) = self.places.held_mut(at) {
            place.opened = self.options.decides && !offered;
            place.former = former;
        }
        Ok(())
    }

    /// The program's word on the transfer offered that holds `place`: it is taken, or refused for
    /// its cause and the place is free again. `false` when no transfer there awaits the program's
    /// word: none is offered there, the program has said, or its time is over.
    #[inline(never)]
    pub fn admit(&mut self, place: usize, admission: Admission, now_ms: u64) -> bool {
        let Some(Some(slot)) = self.places.get_mut(place) else {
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

    /// The first place in `state`.
    fn place_in(&self, state: ReceivingState) -> Option<usize> {
        let is = |slot: &Option<PlaceSlot>| slot.as_ref().is_some_and(|p| p.state() == state);
        self.places.iter().position(is)
    }

    /// What says where a piece stands in a message a place holds.
    #[inline]
    fn cut(&self, total: Option<u64>, first: Option<u64>, arrived: usize, agreed: u64) -> Cut {
        let arrival = self.plan.order == PieceOrder::Arrival;
        // Pieces of a size agreed on are all as long as the first, but the last.
        let agreed = (agreed != 0).then_some(PieceSize::First);
        Cut {
            piece_size: self.plan.piece_size.or(agreed),
            total_max: self.plan.total_max.min(self.place_bytes as u64),
            total,
            first,
            next: arrival.then_some(arrived as u64),
        }
    }

    /// Give the place at `at` to a transfer, by `event`.
    fn take(&mut self, at: usize, terms: Terms, event: ReceivingEvent, now_ms: u64) {
        self.drive_place(at, ReceivingEvent::LingerOver, now_ms);
        let Some(place) = self.places.held_mut(at) else {
            return;
        };
        place.terms = terms;
        place.again = false;
        place.renamed = false;
        place.heard_ms = now_ms;
        place.empty();
        self.drive_place(at, event, now_ms);
    }

    /// The transfer of the place at `at` is at its first piece again.
    #[inline(never)]
    fn begin_again(&mut self, at: usize, now_ms: u64) {
        let offered = self.plan.class(Class::Offer).is_some();
        let Some(place) = self.places.held_mut(at) else {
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
                let terms = place.terms;
                self.take(at, terms, ReceivingEvent::OfferTaken, now_ms);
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
    pub(super) fn take_piece(&mut self, message: &Message<'_>, from: Option<Node>, now_ms: u64) {
        let unoffered = self.plan.class(Class::Offer).is_none();
        let arrival = self.plan.order == PieceOrder::Arrival;
        // A piece in arrival order says no place, so any may be a transfer's first.
        let front = arrival || message.role(Role::Index).or(message.role(Role::Offset)) == Some(0);
        let mut place = self.place_of(message);
        if front {
            let again = |at: &usize| {
                self.places.held(*at).is_some_and(|place| {
                    // In arrival order a piece of a transfer under way is its next, not its first.
                    let under_way = arrival && place.state() == ReceivingState::Receiving;
                    place.again || (unoffered && !under_way)
                })
            };
            if let Some(at) = place.filter(again) {
                self.begin_again(at, now_ms);
                place = self.place_of(message);
            }
            // Nothing is offered: the first piece opens its transfer.
            if unoffered && place.is_none() {
                // Nothing is answered, so a transfer that cannot be taken is passed over.
                let _ = self.open(offer_of(message), message, from, now_ms);
                place = self.place_of(message);
            }
        }
        let Some(at) = place else {
            return self.heard_renamed(message, now_ms);
        };
        self.heard(at, now_ms);
        match self.join(at, message) {
            Joined::Nothing => {}
            Joined::Part => self.part_taken(at, now_ms),
            Joined::Whole => self.whole_taken(at, now_ms),
            Joined::Wrong => self.broken(at, Failure::Broken, now_ms),
        }
    }

    /// The piece that has just come to the place at `at` is the last its message lacked.
    #[inline(never)]
    fn whole_taken(&mut self, at: usize, now_ms: u64) {
        // An offer heard before the message was whole was of it; one heard after is another's
        // under the id (`offered_since_whole`).
        if let Some(place) = self.places.held_mut(at) {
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

    /// `message` was heard of a transfer whose place another message took, if it is one's.
    #[inline(never)]
    fn heard_renamed(&mut self, message: &Message<'_>, now_ms: u64) {
        if let Some(at) = self.renamed_place_of(message) {
            self.heard(at, now_ms);
        }
    }

    /// Join the piece `message` to the message of the place at `at`.
    #[inline]
    fn join(&mut self, at: usize, message: &Message<'_>) -> Joined {
        let Some(place) = self.places.held(at) else {
            return Joined::Nothing;
        };
        if place.state() != ReceivingState::Receiving {
            return Joined::Nothing;
        }
        let (total, first, arrived) = (place.total, place.first, place.arrived.front());
        let agreed = place.terms.piece_bytes;
        // No piece is longer than this side answered, or takes.
        let most = match agreed {
            0 => u64::try_from(self.piece_bytes.get()).unwrap_or(u64::MAX),
            agreed => agreed,
        };
        if message.chunk.len() as u64 > most {
            return Joined::Wrong;
        }
        let stated = message.role(Role::Total);
        if stated.is_some() && total.is_some() && stated != total {
            return Joined::Wrong;
        }
        let total = total.or(stated);
        let start = match self.cut(total, first, arrived, agreed).place(message) {
            Ok(start) => start,
            // It may be placed once the first piece comes, when it comes again.
            Err(NoPlace::FirstPieceMissing) if self.plan.order != PieceOrder::Strict => {
                return Joined::Nothing
            }
            Err(_) => return Joined::Wrong,
        };
        let Ok(start) = usize::try_from(start) else {
            return Joined::Wrong;
        };
        // The cut holds the end inside the place.
        let end = start + message.chunk.len();
        let last = message.role(Role::Last).is_some_and(|last| last != 0);
        let total = total.or(last.then_some(end as u64));
        if last && total != Some(end as u64) {
            return Joined::Wrong;
        }
        let Some(place) = self.places.held_mut(at) else {
            return Joined::Nothing;
        };
        if self.plan.order == PieceOrder::Strict && start > place.arrived.front() {
            return Joined::Wrong;
        }
        place.total = total;
        match place.arrived.add(start, end) {
            Added::New => {}
            Added::Held | Added::Full => return Joined::Nothing,
        }
        if start == 0 {
            place.first = Some(message.chunk.len() as u64);
        }
        let whole = total == Some(place.arrived.front() as u64);
        let room = self.room.get_mut(at * self.place_bytes..);
        match room.and_then(|room| room.get_mut(start..end)) {
            Some(bytes) => bytes.copy_from_slice(message.chunk),
            None => return Joined::Wrong,
        }
        match whole {
            true => Joined::Whole,
            false => Joined::Part,
        }
    }

    /// A sender says it has sent every piece, and asks whether the message is there.
    pub(super) fn asked_for_end(&mut self, message: &Message<'_>, from: Option<Node>, now_ms: u64) {
        let renamed = self.renamed_place_of(message);
        match self.place_of(message) {
            // The end may be another message's under the id, overtaking its first piece: the
            // sender asks again, and by then a piece has said which. An offer of the message held
            // that is late past all its pieces costs its sender the word on it.
            Some(at) if self.offered_since_whole(at) => self.heard(at, now_ms),
            Some(at) => {
                self.heard(at, now_ms);
                self.fail(at, ReceivingEvent::EndAsked, Failure::Incomplete, 0, now_ms);
            }
            None if !self.is_addressed(message) => {}
            // Under the name of the message a place holds, whose pieces were another's and were
            // not kept: that one is not there.
            None if renamed.is_some() => {
                if let Some(at) = renamed {
                    self.heard(at, now_ms);
                }
                if let Some(result) = self.plan.result(OfferResult::NotHeld) {
                    self.say_to(message, from, Class::EndAnswer, result, None, 0);
                }
            }
            // A transfer this side has let go of, or never held: there is nothing more to say of
            // it, so its sender may end it as done.
            None => {
                let result = self.plan.result(OfferResult::Accepted).unwrap_or(0);
                let moved = message.role(Role::Moved).unwrap_or(0);
                self.say_to(message, from, Class::EndAnswer, result, None, moved);
            }
        }
    }

    /// Whether the place at `at` holds or remembers a message whole and its id was offered again
    /// since, by a sender made again whose quiet time ended while the program held the message.
    fn offered_since_whole(&self, at: usize) -> bool {
        self.places.held(at).is_some_and(|place| {
            let state = place.state();
            let whole = holding_of(state).is_some() || end_word_of(state) == Some(EndWord::There);
            place.again && whole
        })
    }

    /// A sender gives a transfer up.
    pub(super) fn sender_aborted(
        &mut self,
        message: &Message<'_>,
        from: Option<Node>,
        now_ms: u64,
    ) {
        let Some(at) = self.place_of(message) else {
            self.heard_renamed(message, now_ms);
            if self.is_addressed(message) {
                let result = self.plan.result(OfferResult::Accepted).unwrap_or(0);
                self.say_to(message, from, Class::AbortAnswer, result, None, 0);
            }
            return;
        };
        if let Some(place) = self.places.held_mut(at) {
            if place.state() == ReceivingState::Receiving {
                place.said = message.role(Role::Reason);
            }
        }
        self.fail(
            at,
            ReceivingEvent::SenderAborted,
            Failure::Aborted,
            0,
            now_ms,
        );
    }

    /// A message for this node written in another version of the protocol: a piece gives its
    /// transfer up, for the reason `broken`; any other, an offer too, is passed over.
    pub(super) fn other_version(&mut self, message: &Message<'_>, now_ms: u64) {
        if message.class != Class::Piece {
            return;
        }
        if let Some(at) = self.place_of(message) {
            self.broken(at, Failure::Version, now_ms);
        }
    }

    /// No link reaches `node` any more: every transfer received from it fails at once. `false` when
    /// none was being received from it.
    pub(super) fn senders_gone(&mut self, node: Node, now_ms: u64) -> bool {
        let reason = self.plan.reason(AbortReason::Gone).unwrap_or(0);
        let mut any = false;
        for at in 0..self.places.len() {
            let state = self
                .places
                .held(at)
                .and_then(|place| (place.terms.node == Some(node)).then(|| place.state()));
            // A transfer the program still judges is over as if its sender gave it up.
            if state == Some(ReceivingState::Deciding) {
                self.drive_place(at, ReceivingEvent::SenderAborted, now_ms);
                any = true;
            }
            if state == Some(ReceivingState::Receiving) {
                // Its sender may hear the abort again once a link reaches it, and nothing waits on
                // that.
                let event = ReceivingEvent::ReceiverCancelled;
                self.fail(at, event, Failure::Gone, reason, now_ms);
                any = true;
            }
        }
        any
    }

    /// What the place at `at` waits for is over, or not.
    pub(super) fn place_due(&mut self, at: usize, now_ms: u64) {
        let Some(place) = self.places.held(at) else {
            return;
        };
        if place.due.is_none_or(|due| due > now_ms) {
            return;
        }
        let lease = self.plan.reason(AbortReason::Lease).unwrap_or(0);
        match clock_of(place.state()) {
            // The receiver is there and cannot say: busy, so the sender asks again.
            Some(Clock::Decision) => {
                if let Some(place) = self.places.held_mut(at) {
                    place.refusal = Refusal::Busy;
                }
                self.drive_place(at, ReceivingEvent::DecisionOver, now_ms);
            }
            Some(Clock::Lease) => {
                let event = ReceivingEvent::LeaseOver;
                self.fail(at, event, Failure::Lease, lease, now_ms);
            }
            // A message the program said nothing of is not received: given up for its lease.
            Some(Clock::Judgement) => {
                if let Some(place) = self.places.held_mut(at) {
                    place.why = Failure::Lease;
                    place.reason = lease;
                }
                self.drive_place(at, ReceivingEvent::JudgeOver, now_ms);
            }
            Some(Clock::Linger) => self.drive_place(at, ReceivingEvent::LingerOver, now_ms),
            None => {}
        }
    }

    /// What the program is to be told of the place at `at` ([`PlaceSlot::tells`]).
    #[inline(never)]
    pub(super) fn place_event(&mut self, at: usize) -> Option<Event> {
        let place = self.places.held_mut(at)?;
        let offer = place.terms.offer;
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
                let (heard_ms, lingers) = (place.heard_ms, place.terms.linger_ms(&self.options));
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
        let slot = self.places.get(place)?.as_ref()?;
        holding_of(slot.state())?;
        let len = usize::try_from(slot.total?).ok()?;
        self.room.get(place * self.place_bytes..)?.get(..len)
    }

    /// Give back the message received whole in `place`. `false` when there is none, or the program
    /// has still to judge it.
    #[inline(never)]
    pub fn give_back(&mut self, place: usize, now_ms: u64) -> bool {
        let state = self
            .places
            .get(place)
            .and_then(|slot| slot.as_ref())
            .map(PlaceSlot::state);
        if state.and_then(holding_of) != Some(Holding::Kept) {
            return false;
        }
        self.drive_place(place, ReceivingEvent::MessageReturned, now_ms);
        // A place renamed lingers too: the transfer that took its name is not there, and is
        // answered so while it lingers rather than as a stranger.
        let lingers = self
            .places
            .held(place)
            .map_or(0, |slot| slot.terms.linger_ms(&self.options));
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
        let Some(Some(slot)) = self.places.get(place) else {
            return Err(Unjudged::NotJudging);
        };
        if holding_of(slot.state()) != Some(Holding::Judged) {
            return Err(Unjudged::NotJudging);
        }
        let event = match verdict {
            Verdict::Keep => ReceivingEvent::MessageJudged,
            Verdict::Reject(reason) => {
                let reason = self.plan.reason(reason).ok_or(Unjudged::Unnamed)?;
                if let Some(slot) = self.places.held_mut(place) {
                    slot.why = Failure::Rejected;
                    slot.reason = reason;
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
        let is = |slot: &Option<PlaceSlot>| {
            let of = |p: &PlaceSlot| p.names(&called) && p.state() == ReceivingState::Receiving;
            slot.as_ref().is_some_and(of)
        };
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
