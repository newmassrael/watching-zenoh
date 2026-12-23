// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TRANSFER PROTOCOL as plain data: what its messages are and where their numbers stand, for a
//! node that reads and writes them with no allocator.
//!
//! It is the description's resolved form, of fixed size: one row for each class of message, every
//! name a number. A node reads the description into it when it opens
//! (`transfer_protocol::TransferProtocol::plan`), or links it as a constant.

use core::num::NonZeroU64;

#[cfg(feature = "alloc")]
use crate::json_doc::place_in;
use crate::layout_table::{Cell, Layout};

/// The most layouts, and the most channels, one protocol has.
pub const MAX_CHANNELS: usize = 8;

/// What a message of a transfer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// The sender asks a receiver to take a transfer.
    Offer,
    /// The receiver's word on an offer.
    Answer,
    /// One piece of the message.
    Piece,
    /// The sender says it has sent every piece.
    End,
    /// The receiver's word on that.
    EndAnswer,
    /// Either side gives the transfer up.
    Abort,
    /// The other side's word on that.
    AbortAnswer,
}

impl Class {
    /// Every class, in the order a transfer meets them.
    pub const ALL: [Self; 7] = [
        Self::Offer,
        Self::Answer,
        Self::Piece,
        Self::End,
        Self::EndAnswer,
        Self::Abort,
        Self::AbortAnswer,
    ];

    /// What a description calls it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Offer => "offer",
            Self::Answer => "answer",
            Self::Piece => "piece",
            Self::End => "end",
            Self::EndAnswer => "end_answer",
            Self::Abort => "abort",
            Self::AbortAnswer => "abort_answer",
        }
    }

    /// The class this one answers.
    pub const fn answers(self) -> Option<Self> {
        match self {
            Self::Answer => Some(Self::Offer),
            Self::EndAnswer => Some(Self::End),
            Self::AbortAnswer => Some(Self::Abort),
            Self::Offer | Self::Piece | Self::End | Self::Abort => None,
        }
    }

    /// The class `word` is.
    #[cfg(feature = "alloc")]
    pub(crate) fn of_word(word: &str) -> Option<Self> {
        let at = place_in(Self::WORDS, word)?;
        Self::ALL.get(at).copied()
    }

    /// The words of every class, in the order of [`Self::ALL`].
    #[cfg(feature = "alloc")]
    const WORDS: &'static str = "offer, answer, piece, end, end_answer, abort, abort_answer";

    /// Whether a message of the class may play `role`.
    #[cfg(feature = "alloc")]
    pub(crate) const fn plays(self, role: Role) -> bool {
        role.played_by() & (1 << self as u8) != 0
    }
}

/// What a number of a message means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Which transfer the message is of.
    Id,
    /// Who sends the transfer's message.
    Sender,
    /// Who receives it.
    Receiver,
    /// Which message it is, by the number a table of keys knows it by.
    Target,
    /// How many bytes it has.
    Total,
    /// How many bytes a piece should have.
    PieceBytes,
    /// How long the transfer may be silent, in milliseconds.
    LeaseMs,
    /// What the receiver says of it.
    Result,
    /// How many bytes the receiver has room for.
    Room,
    /// When to ask a busy receiver again, in milliseconds.
    RetryMs,
    /// How many bytes were moved.
    Moved,
    /// Which side gave the transfer up.
    Initiator,
    /// Why.
    Reason,
    /// Which piece this is, counted from 0.
    Index,
    /// Where the piece starts in the message, in bytes.
    Offset,
    /// Whether it is the last piece: any value but 0.
    Last,
    /// How many bytes of the message follow the header.
    ChunkBytes,
    /// Which instance of the message it is, by its key: the transfers of one message under two
    /// keys are two.
    Key,
    /// The version of the protocol the message is written in.
    Version,
}

impl Role {
    /// Every role.
    pub const ALL: [Self; 19] = [
        Self::Id,
        Self::Sender,
        Self::Receiver,
        Self::Target,
        Self::Total,
        Self::PieceBytes,
        Self::LeaseMs,
        Self::Result,
        Self::Room,
        Self::RetryMs,
        Self::Moved,
        Self::Initiator,
        Self::Reason,
        Self::Index,
        Self::Offset,
        Self::Last,
        Self::ChunkBytes,
        Self::Key,
        Self::Version,
    ];

    /// What a description calls it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Sender => "sender",
            Self::Receiver => "receiver",
            Self::Target => "target",
            Self::Total => "total",
            Self::PieceBytes => "piece_bytes",
            Self::LeaseMs => "lease_ms",
            Self::Result => "result",
            Self::Room => "room",
            Self::RetryMs => "retry_ms",
            Self::Moved => "moved",
            Self::Initiator => "initiator",
            Self::Reason => "reason",
            Self::Index => "index",
            Self::Offset => "offset",
            Self::Last => "last",
            Self::ChunkBytes => "chunk_bytes",
            Self::Key => "key",
            Self::Version => "version",
        }
    }

    /// The role `word` is.
    #[cfg(feature = "alloc")]
    pub(crate) fn of_word(word: &str) -> Option<Self> {
        let at = place_in(Self::WORDS, word)?;
        Self::ALL.get(at).copied()
    }

    /// The words of every role, in the order of [`Self::ALL`].
    #[cfg(feature = "alloc")]
    const WORDS: &'static str = "id, sender, receiver, target, total, piece_bytes, lease_ms, \
                                 result, room, retry_ms, moved, initiator, reason, index, offset, \
                                 last, chunk_bytes, key, version";

    /// The classes a message of which may play the role, a bit for each.
    #[cfg(feature = "alloc")]
    const fn played_by(self) -> u8 {
        const OFFER: u8 = 1 << Class::Offer as u8;
        const ANSWER: u8 = 1 << Class::Answer as u8;
        const PIECE: u8 = 1 << Class::Piece as u8;
        const END: u8 = 1 << Class::End as u8;
        const END_ANSWER: u8 = 1 << Class::EndAnswer as u8;
        const ABORT: u8 = 1 << Class::Abort as u8;
        const ABORT_ANSWER: u8 = 1 << Class::AbortAnswer as u8;
        match self {
            // What says which transfer a message is of, and of which version of the protocol, may
            // stand in every message.
            Self::Id | Self::Sender | Self::Receiver | Self::Target | Self::Key | Self::Version => {
                u8::MAX
            }
            Self::Total => OFFER | PIECE,
            Self::PieceBytes | Self::LeaseMs => OFFER | ANSWER,
            Self::Result => ANSWER | END_ANSWER | ABORT_ANSWER,
            Self::Room | Self::RetryMs => ANSWER,
            Self::Moved => END | END_ANSWER | ABORT | ABORT_ANSWER,
            Self::Initiator | Self::Reason => ABORT | ABORT_ANSWER,
            Self::Index | Self::Offset | Self::Last | Self::ChunkBytes => PIECE,
        }
    }
}

/// Whom the messages of a channel are sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// Whoever subscribes to the channel's key.
    Key,
    /// The one node a message is for, over the link that reaches it.
    Node,
}

/// How many bytes every piece but a transfer's last has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceSize {
    /// As many as its first piece.
    First,
    /// This many, never none: the protocol's reader refuses a size of no bytes.
    Bytes(NonZeroU64),
}

/// Where each piece of a transfer stands, and what a piece out of its turn does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceOrder {
    /// Where its `index` or `offset` says, in whatever order the pieces come.
    Any,
    /// Where its `index` or `offset` says, and a piece out of its turn ends the transfer.
    Strict,
    /// Right after the bytes that arrived before it: a piece says no place of its own, so the
    /// link it comes over keeps the pieces in the order they were put.
    Arrival,
}

impl PieceOrder {
    /// The word a description writes for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Strict => "strict",
            Self::Arrival => "arrival",
        }
    }
}

/// What a receiver answers an offer, or the end of a transfer: the one table of the words a
/// protocol's `results` name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OfferResult {
    /// It takes the transfer.
    Accepted,
    /// It has no room for the message now; the answer says how much it has.
    NoRoom,
    /// It takes as many transfers at once as it can; the answer says when to ask again.
    Busy,
    /// It takes no message of the target offered.
    Unsupported,
    /// It can never take a message of the size offered: more than it takes in all, or in more
    /// pieces than their numbers count.
    InvalidSize,
    /// The offer breaks the protocol: not for this receiver, of no bytes, of pieces of no bytes.
    InvalidParameter,
    /// Asked the end of a transfer, it does not hold the message whole: it never became whole,
    /// or it was given up. A protocol that names it not says nothing of such an end.
    NotHeld,
}

impl OfferResult {
    /// Every result, in the order of the table.
    pub const ALL: [Self; 7] = [
        Self::Accepted,
        Self::NoRoom,
        Self::Busy,
        Self::Unsupported,
        Self::InvalidSize,
        Self::InvalidParameter,
        Self::NotHeld,
    ];

    /// The word a description writes for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::NoRoom => "no_room",
            Self::Busy => "busy",
            Self::Unsupported => "unsupported",
            Self::InvalidSize => "invalid_size",
            Self::InvalidParameter => "invalid_parameter",
            Self::NotHeld => "not_held",
        }
    }

    /// The result `word` names.
    #[cfg(feature = "alloc")]
    pub fn of_word(word: &str) -> Option<Self> {
        let at = place_in(Self::WORDS, word)?;
        Self::ALL.get(at).copied()
    }

    /// The words of every result, in the order of [`Self::ALL`].
    #[cfg(feature = "alloc")]
    const WORDS: &'static str =
        "accepted, no_room, busy, unsupported, invalid_size, invalid_parameter, not_held";
}

/// What a receiver's word on an offer, or on the end of a transfer, comes to, whatever the protocol
/// calls its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Answered {
    /// It takes the transfer, or has its message.
    Accepted,
    /// It is to be asked again.
    Busy,
    /// It does not, for one cause or another.
    Refused,
}

impl Answered {
    /// Every one.
    pub const ALL: [Self; 3] = [Self::Accepted, Self::Busy, Self::Refused];

    /// [`TransferPlan::answered`] of a message that `states` a result, the one `named` where its
    /// protocol names it.
    #[inline]
    pub(crate) fn by(class: Class, states: bool, named: Option<OfferResult>) -> Option<Self> {
        match (class, named) {
            (Class::EndAnswer, None) if !states => Some(Self::Accepted),
            (Class::Answer | Class::EndAnswer, Some(OfferResult::Accepted)) => Some(Self::Accepted),
            (Class::Answer, Some(OfferResult::Busy)) => Some(Self::Busy),
            (Class::Answer | Class::EndAnswer, _) => Some(Self::Refused),
            _ => None,
        }
    }

    /// The word a machine reads for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Busy => "busy",
            Self::Refused => "refused",
        }
    }
}

/// The value each [`OfferResult`] has in a protocol, by its place in [`OfferResult::ALL`].
pub type Results = [Option<u64>; OfferResult::ALL.len()];

/// Why an endpoint gives a transfer up, as the abort it sends says: the one table of the words a
/// protocol's `reasons` name for it. A protocol may name other reasons, which a sender gives and an
/// endpoint reads, and never sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AbortReason {
    /// The message cannot become whole, or the program will not take it whole.
    Broken,
    /// The transfer was silent, or the program said nothing of it, for longer than it may.
    Lease,
    /// No link reaches the other side any more.
    Gone,
}

impl AbortReason {
    /// Every reason, in the order of the table.
    pub const ALL: [Self; 3] = [Self::Broken, Self::Lease, Self::Gone];

    /// The word a description writes for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Broken => "broken",
            Self::Lease => "lease",
            Self::Gone => "gone",
        }
    }

    /// The reason `word` names.
    #[cfg(feature = "alloc")]
    pub fn of_word(word: &str) -> Option<Self> {
        let at = place_in(Self::WORDS, word)?;
        Self::ALL.get(at).copied()
    }

    /// The words of every reason, in the order of [`Self::ALL`].
    #[cfg(feature = "alloc")]
    const WORDS: &'static str = "broken, lease, gone";
}

/// The value each [`AbortReason`] has in a protocol, by its place in [`AbortReason::ALL`].
pub type Reasons = [Option<u64>; AbortReason::ALL.len()];

/// The run of an id's bits that counts from one transfer to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdCount {
    /// The lowest bit.
    pub lsb: u8,
    /// How many bits.
    pub width: u8,
}

impl IdCount {
    /// The number the counting bits of `id` hold.
    pub const fn count(self, id: u64) -> u64 {
        (id >> self.lsb) & (u64::MAX >> (64 - self.width))
    }

    /// The number the other bits of `id` hold, read as one run: the sender's own.
    pub const fn own(self, id: u64) -> u64 {
        let below = id & !(u64::MAX << self.lsb);
        let above = match id.checked_shr(self.lsb as u32 + self.width as u32) {
            Some(above) => above,
            None => 0,
        };
        (above << self.lsb) | below
    }
}

/// Where the number that plays each role stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Roles {
    /// The roles that have a place, a bit for each. A message is read and written by walking these,
    /// so it costs the places its class has and not every role there is.
    placed: u32,
    /// The place of each role; nowhere for one without.
    cells: [Cell; Role::ALL.len()],
}

const _: () = assert!(Role::ALL.len() <= u32::BITS as usize);

impl Roles {
    /// No role has a place.
    pub const NONE: Self = Self {
        placed: 0,
        cells: [Cell {
            field: 0,
            lsb: 0,
            width: 0,
        }; Role::ALL.len()],
    };

    /// Where the number that plays `role` stands.
    #[inline]
    pub const fn cell(&self, role: Role) -> Option<Cell> {
        match self.placed & (1 << role as u32) {
            0 => None,
            _ => Some(self.cells[role as usize]),
        }
    }

    /// Let the number that plays `role` stand at `cell`.
    pub const fn place(&mut self, role: Role, cell: Cell) {
        self.placed |= 1 << role as u32;
        self.cells[role as usize] = cell;
    }

    /// The roles that have a place, and it.
    #[inline]
    pub fn placed(&self) -> impl Iterator<Item = (Role, Cell)> + '_ {
        let mut left = self.placed;
        core::iter::from_fn(move || {
            let at = left.trailing_zeros() as usize;
            let next = (*Role::ALL.get(at)?, *self.cells.get(at)?);
            left &= left.wrapping_sub(1);
            Some(next)
        })
    }
}

/// One class of message: the channel that carries it, what tells it from the others there, and
/// where its numbers stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassPlan<'t> {
    /// The channel, by its place in the protocol's list.
    pub channel: u8,
    /// Whom its messages are sent to.
    pub to: To,
    /// The layout of its messages, which every class of one channel has.
    pub layout: Layout<'t>,
    /// The values that make a message one of the class.
    pub when: &'t [(Cell, u64)],
    /// Where its numbers stand.
    pub roles: &'t Roles,
}

const _: () = assert!(Class::ALL.len() <= u8::BITS as usize);

/// A transfer protocol as a node runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferPlan<'t> {
    /// The classes it has, by [`Class`].
    pub classes: [Option<ClassPlan<'t>>; Class::ALL.len()],
    /// The classes each channel carries, a bit for each [`Class`]: a message is told among the
    /// ones of its channel, so reading it costs those and not every class there is.
    pub carried: [u8; MAX_CHANNELS],
    /// How many bytes every piece but the last has, when a piece says its index.
    pub piece_size: Option<PieceSize>,
    /// Where each piece stands, and what a piece out of its turn does.
    pub order: PieceOrder,
    /// The bits of an id that count; `None` when no message states one.
    pub id_count: Option<IdCount>,
    /// The value of each result the protocol names, by [`OfferResult`].
    pub results: Results,
    /// The value of each reason of an abort the protocol names, by [`AbortReason`].
    pub reasons: Reasons,
    /// The version of the protocol this node writes and reads; `None` when no message states one.
    pub version: Option<u64>,
    /// The largest message the protocol moves.
    pub total_max: u64,
}

impl<'t> TransferPlan<'t> {
    /// The value of `result`, when the protocol names it.
    #[inline]
    pub const fn result(&self, result: OfferResult) -> Option<u64> {
        self.results[result as usize]
    }

    /// The value of `reason`, when the protocol names it.
    #[inline]
    pub const fn reason(&self, reason: AbortReason) -> Option<u64> {
        self.reasons[reason as usize]
    }

    /// The result `value` is, when the protocol names one so. A value `not_held` shares with
    /// another is that other's, whose answer to an end comes to a refusal as `not_held`'s does.
    // Out of line: an answer's result is looked up where it is kept and where it is weighed.
    #[inline(never)]
    pub fn result_of(&self, value: u64) -> Option<OfferResult> {
        let at = self.results.iter().position(|v| *v == Some(value))?;
        OfferResult::ALL.get(at).copied()
    }

    /// What a message of `class` that states `result` comes to; `None` for one that answers neither
    /// an offer nor an end. A result the protocol does not name takes nothing, and an end is
    /// answered as done where its answer states none.
    #[inline]
    pub fn answered(&self, class: Class, result: Option<u64>) -> Option<Answered> {
        let named = result.and_then(|value| self.result_of(value));
        Answered::by(class, result.is_some(), named)
    }

    /// The row of `class`.
    #[inline]
    pub fn class(&self, class: Class) -> Option<&ClassPlan<'t>> {
        self.classes.get(class as usize)?.as_ref()
    }

    /// The rows of the classes the channel at `channel` carries, none where there is no such
    /// channel.
    #[inline]
    pub fn carried_by(
        &self,
        channel: usize,
    ) -> impl Iterator<Item = (Class, &ClassPlan<'t>)> + Clone {
        let mut left = self.carried.get(channel).copied().unwrap_or(0);
        core::iter::from_fn(move || {
            let at = left.trailing_zeros() as usize;
            let next = (*Class::ALL.get(at)?, self.classes.get(at)?.as_ref()?);
            left &= left.wrapping_sub(1);
            Some(next)
        })
    }

    /// Whether every message of the protocol states `role`, so that two transfers that differ in
    /// it are told apart by each of their messages.
    pub fn tells_apart(&self, role: Role) -> bool {
        let mut rows = self.classes.iter().flatten().peekable();
        rows.peek().is_some() && rows.all(|row| row.roles.cell(role).is_some())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "alloc")]
    use super::{AbortReason, Class, OfferResult};
    use super::{Cell, Role, Roles};

    /// The words a reader looks for are those each thing is called, in the order of its list.
    /// Turned red by a word of a `WORDS` written otherwise, left out, or out of its place.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_word_is_looked_for_where_its_own_stands() {
        for class in Class::ALL {
            assert_eq!(Class::of_word(class.word()), Some(class));
        }
        for role in Role::ALL {
            assert_eq!(Role::of_word(role.word()), Some(role));
        }
        for result in OfferResult::ALL {
            assert_eq!(OfferResult::of_word(result.word()), Some(result));
        }
        for reason in AbortReason::ALL {
            assert_eq!(AbortReason::of_word(reason.word()), Some(reason));
        }
        assert_eq!(Class::of_word("id"), None);
        assert_eq!(Role::of_word("offer"), None);
        assert_eq!(Role::of_word(""), None);
    }

    /// The classes of a role, against the roles of a class as the protocol states them. Turned red
    /// by a class `played_by` adds or leaves out.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_role_is_played_by_the_classes_that_say_it() {
        use Class::{Abort, AbortAnswer, Answer, End, EndAnswer, Offer, Piece};
        let every = Class::ALL;
        let of = |role: Role| -> &[Class] {
            match role {
                Role::Total => &[Offer, Piece],
                Role::PieceBytes | Role::LeaseMs => &[Offer, Answer],
                Role::Result => &[Answer, EndAnswer, AbortAnswer],
                Role::Room | Role::RetryMs => &[Answer],
                Role::Moved => &[End, EndAnswer, Abort, AbortAnswer],
                Role::Initiator | Role::Reason => &[Abort, AbortAnswer],
                Role::Index | Role::Offset | Role::Last | Role::ChunkBytes => &[Piece],
                _ => &every,
            }
        };
        for role in Role::ALL {
            for class in Class::ALL {
                assert_eq!(
                    class.plays(role),
                    of(role).contains(&class),
                    "{class:?} {role:?}"
                );
            }
        }
    }

    const fn at(field: u8) -> Cell {
        Cell {
            field,
            lsb: 0,
            width: 8,
        }
    }

    #[test]
    fn only_the_roles_that_have_a_place_are_walked() {
        assert_eq!(Roles::NONE.placed().next(), None);
        let mut roles = Roles::NONE;
        // The first role and the last, placed out of their order.
        for (role, field) in [(Role::Version, 1), (Role::Id, 2), (Role::Last, 3)] {
            roles.place(role, at(field));
        }
        assert!(roles.placed().eq([
            (Role::Id, at(2)),
            (Role::Last, at(3)),
            (Role::Version, at(1)),
        ]));
        assert_eq!(roles.cell(Role::Last), Some(at(3)));
        assert_eq!(roles.cell(Role::Total), None);
    }

    #[test]
    fn every_role_can_have_a_place() {
        let mut roles = Roles::NONE;
        for (role, field) in Role::ALL.into_iter().zip(0..) {
            roles.place(role, at(field));
        }
        let placed = roles.placed().map(|(role, cell)| (role, cell.field));
        assert!(placed.eq(Role::ALL.into_iter().zip(0..)));
    }
}
