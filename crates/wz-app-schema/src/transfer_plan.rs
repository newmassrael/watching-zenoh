// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TRANSFER PROTOCOL as plain data: what its messages are and where their numbers stand, for a
//! node that reads and writes them with no allocator.
//!
//! It is the description's resolved form, of fixed size: one row for each class of message, every
//! name a number. A node reads the description into it when it opens
//! (`transfer_protocol::TransferProtocol::plan`), or links it as a constant.

use crate::layout_table::{Cell, Layout};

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

    /// Whether a message of the class may play `role`.
    #[cfg(feature = "alloc")]
    pub(crate) const fn plays(self, role: Role) -> bool {
        match role {
            // What says which transfer a message is of, and of which version of the protocol, may
            // stand in every message.
            Role::Id | Role::Sender | Role::Receiver | Role::Target | Role::Key | Role::Version => {
                true
            }
            Role::Total => matches!(self, Self::Offer | Self::Piece),
            Role::PieceBytes | Role::LeaseMs => matches!(self, Self::Offer | Self::Answer),
            Role::Result => matches!(self, Self::Answer | Self::EndAnswer | Self::AbortAnswer),
            Role::Room | Role::RetryMs => matches!(self, Self::Answer),
            Role::Moved => !matches!(self, Self::Offer | Self::Answer | Self::Piece),
            Role::Initiator | Role::Reason => matches!(self, Self::Abort | Self::AbortAnswer),
            Role::Index | Role::Offset | Role::Last | Role::ChunkBytes => {
                matches!(self, Self::Piece)
            }
        }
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
    /// This many.
    Bytes(u64),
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

/// The run of an id's bits that counts from one transfer to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdCount {
    /// The lowest bit.
    pub lsb: u8,
    /// How many bits.
    pub width: u8,
}

/// Where the number that plays each role stands, by [`Role`].
pub type Roles = [Option<Cell>; Role::ALL.len()];

/// The cell of `roles` that plays `role`.
#[inline]
pub const fn role_cell(roles: &Roles, role: Role) -> Option<Cell> {
    roles[role as usize]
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

/// A transfer protocol as a node runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferPlan<'t> {
    /// The classes it has, by [`Class`].
    pub classes: [Option<ClassPlan<'t>>; Class::ALL.len()],
    /// How many bytes every piece but the last has, when a piece says its index.
    pub piece_size: Option<PieceSize>,
    /// Where each piece stands, and what a piece out of its turn does.
    pub order: PieceOrder,
    /// The bits of an id that count; `None` when no message states one.
    pub id_count: Option<IdCount>,
    /// The result that takes a transfer.
    pub accepted: Option<u64>,
    /// The result that asks to be asked again.
    pub busy: Option<u64>,
    /// The result that refuses a transfer.
    pub refused: Option<u64>,
    /// The reason of an abort for a message that cannot become whole.
    pub broken: Option<u64>,
    /// The reason of an abort for a transfer silent for longer than it may.
    pub lease: Option<u64>,
    /// The reason of an abort for a message written in another version of the protocol.
    pub other_version: Option<u64>,
    /// The reason of an abort for a transfer whose other side no link reaches any more.
    pub gone: Option<u64>,
    /// The version of the protocol this node writes and reads; `None` when no message states one.
    pub version: Option<u64>,
    /// The largest message the protocol moves.
    pub total_max: u64,
}

impl<'t> TransferPlan<'t> {
    /// The row of `class`.
    #[inline]
    pub const fn class(&self, class: Class) -> Option<&ClassPlan<'t>> {
        self.classes[class as usize].as_ref()
    }

    /// Whether every message of the protocol states `role`, so that two transfers that differ in
    /// it are told apart by each of their messages.
    pub fn tells_apart(&self, role: Role) -> bool {
        let mut rows = self.classes.iter().flatten().peekable();
        rows.peek().is_some() && rows.all(|row| role_cell(row.roles, role).is_some())
    }
}
