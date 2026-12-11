// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The TRANSFERS of a capture: the messages of a described transfer
//! ([`crate::transfer_protocol`]), each read beside the ones before it.
//!
//! A transfer spans several keys. What announces it says how long the message
//! is and which message it is; the pieces, on another key, name it by its id.
//! This is where the two meet: each message is read as its channel describes it,
//! a piece is placed and joined ([`SegmentLedger::join`]), and the message the
//! last one completes is given back with the key it would have been put on.
//!
//! # Whose transfer a message is of
//!
//! A transfer is told by the list its messages travelled, the direction its
//! sender's travelled there, its protocol and its id: the receivers of one
//! transfer answer in the other direction, and two nodes of one link may number
//! theirs alike. An abort is either side's, so one is taken for the transfer of
//! the direction it travelled and, with none there, of the other.
//!
//! # What begins a transfer and what does not
//!
//! An offer that repeats the one before it repeats it: a sender offers once for
//! every receiver and again to a busy one. An offer of a transfer that is over
//! (completed, ended or aborted), or one that says another length or message,
//! begins it anew. A piece of a transfer nothing announced is joined all the
//! same: what is not known of it is the key.
//!
//! # Nothing is guessed
//!
//! A message completed with no announcement seen, or whose number the table of
//! keys does not name, is given with no key and why ([`NoKey`]). A later
//! announcement changes nothing already said.
//!
//! # What is held
//!
//! The bytes of every open transfer together are bounded by the joining's own
//! bound, and the transfers kept by [`MAX_TRANSFERS`]: one more lets go of the
//! one no message named for longest.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::payload::formats::TransferBinding;
use crate::segment_chain::{
    Carrier, Ending, KeyRef, Part, SegmentLedger, StreamKey, Taken, Unjoined,
};
use crate::segment_profile::Misplaced;
use crate::transfer_protocol::{
    self, Class, Message, NoMessage, PieceSize, Role, TransferProtocol,
};

/// The most transfers kept at once.
pub const MAX_TRANSFERS: usize = 4096;

/// What is wrong with a message of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// It is not a message of its channel.
    NoMessage(NoMessage),
    /// The whole it announces or is a piece of cannot be, or not with this in
    /// it.
    Unjoined(Unjoined),
    /// Every piece is as long as the first, which this capture did not see.
    FirstPieceMissing,
    /// It is not as long as a piece of its transfer is.
    PieceLength,
}

impl Fault {
    /// Every fault a reader can be shown.
    pub const ALL: [Self; 11] = [
        Self::NoMessage(NoMessage::Unread(
            wz_app_frame::message_layout::Unread::Short,
        )),
        Self::NoMessage(NoMessage::Unread(
            wz_app_frame::message_layout::Unread::Malformed,
        )),
        Self::NoMessage(NoMessage::NoClass),
        Self::NoMessage(NoMessage::LengthMismatch),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::EmptyTotal)),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::TotalPastMax)),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::EmptyChunk)),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::PastTotal)),
        Self::Unjoined(Unjoined::TotalDisagrees),
        Self::FirstPieceMissing,
        Self::PieceLength,
    ];

    /// The word a machine reads for this fault.
    pub const fn word(self) -> &'static str {
        match self {
            Self::NoMessage(why) => why.word(),
            Self::Unjoined(why) => why.word(),
            Self::FirstPieceMissing => "first_piece_missing",
            Self::PieceLength => "piece_length",
        }
    }
}

/// Why the key of a message that was joined is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoKey {
    /// No message of the transfer seen says which message it is.
    Unannounced,
    /// The table of keys has none for the number it is announced by.
    TargetUnknown,
}

impl NoKey {
    /// Every reason.
    pub const ALL: [Self; 2] = [Self::Unannounced, Self::TargetUnknown];

    /// The word a machine reads for this reason.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Unannounced => "unannounced",
            Self::TargetUnknown => "target_unknown",
        }
    }
}

/// The message a transfer's pieces made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whole {
    /// The number it is announced by, when its protocol announces one.
    pub target: Option<u64>,
    /// The key it is read under: the target's, or the pieces' own for a
    /// protocol that names no target.
    pub key: Result<String, NoKey>,
    /// Its bytes.
    pub bytes: Arc<[u8]>,
}

/// One message of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferMessage {
    /// What it is; `None` for a payload that is none of its channel's.
    pub class: Option<Class>,
    /// Its numbers, by what they mean.
    pub roles: Vec<(Role, u64)>,
    /// What is wrong with it.
    pub fault: Option<Fault>,
    /// What joining it did, the whole apart.
    pub taken: Taken,
    /// The message it completed.
    pub whole: Option<Whole>,
}

impl TransferMessage {
    /// Whether it is a piece, whose bytes after its header are its message's
    /// and not one of their own.
    pub fn is_piece(&self) -> bool {
        self.class == Some(Class::Piece)
    }

    fn faulty(class: Option<Class>, why: Fault) -> Self {
        Self {
            class,
            roles: Vec::new(),
            fault: Some(why),
            taken: Taken::default(),
            whole: None,
        }
    }
}

/// Read `payload` as a message of the channel `binding` names. `None` for one
/// that is not the channel's to read: its layout has a mark, and it has another.
fn read<'b, 'p>(
    binding: &'b TransferBinding,
    payload: &'p [u8],
) -> Option<Result<Message<'b, 'p>, NoMessage>> {
    let channel = &binding.protocol.channels()[binding.channel];
    let read = transfer_protocol::read(&binding.protocol, channel, payload);
    let other =
        matches!(read, Err(NoMessage::Unread(_))) && binding.protocol.layout(channel).is_marked();
    (!other).then_some(read)
}

/// Whether `payload` is a piece of a transfer, by the channel `binding` names.
pub fn is_piece(binding: &TransferBinding, payload: &[u8]) -> bool {
    matches!(read(binding, payload), Some(Ok(message)) if message.row.class() == Class::Piece)
}

/// One message of a capture, for [`TransferLedger::receive`].
#[derive(Debug, Clone, Copy)]
pub struct Sighting<'s> {
    /// The list it travelled.
    pub list: usize,
    /// Whether it travelled from the low end of the list.
    pub from_low: bool,
    /// The key it was put on.
    pub keyexpr: &'s str,
    /// Its payload.
    pub payload: &'s [u8],
}

/// Which transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TransferKey {
    list: usize,
    /// The direction its sender's messages travel.
    from_low: bool,
    protocol: usize,
    id: u64,
}

impl TransferKey {
    /// The stream its pieces are joined in.
    fn stream(&self) -> StreamKey {
        StreamKey {
            list: self.list,
            from_low: Some(self.from_low),
            key: KeyRef::Resolved(String::new()),
            carrier: Carrier::Push,
            stream: vec![self.protocol as u64, self.id],
        }
    }
}

/// What is known of one transfer.
#[derive(Debug, Clone, Default)]
struct Transfer {
    /// The length and the target its offer states, once seen.
    offer: Option<[Option<u64>; 2]>,
    /// How long its first piece is, once seen.
    first_piece: Option<u64>,
    /// Whether it completed, ended or was aborted.
    over: bool,
    /// When a message last named it, by the ledger's own count.
    touched: u64,
}

/// The transfers met so far.
#[derive(Debug, Clone, Default)]
pub struct TransferLedger {
    transfers: BTreeMap<TransferKey, Transfer>,
    pieces: SegmentLedger,
    clock: u64,
}

impl TransferLedger {
    /// A ledger that has met nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many transfers it keeps.
    pub fn len(&self) -> usize {
        self.transfers.len()
    }

    /// Whether it keeps none.
    pub fn is_empty(&self) -> bool {
        self.transfers.is_empty()
    }

    /// What `seen`, put on a key `binding` binds to a channel, is; `None` when
    /// it is not a message of that channel and does not look like one.
    pub fn receive(
        &mut self,
        binding: &TransferBinding,
        seen: &Sighting<'_>,
    ) -> Option<TransferMessage> {
        let message = match read(binding, seen.payload)? {
            Ok(message) => message,
            Err(why) => return Some(TransferMessage::faulty(None, Fault::NoMessage(why))),
        };
        self.clock += 1;
        let protocol = &*binding.protocol;
        let class = message.row.class();
        let key = TransferKey {
            list: seen.list,
            from_low: seen.from_low,
            protocol: binding.protocol_at,
            id: message.role(Role::Id).unwrap_or(0),
        };
        let mut told = TransferMessage {
            class: Some(class),
            roles: Role::ALL
                .iter()
                .filter_map(|role| Some((*role, message.role(*role)?)))
                .collect(),
            fault: None,
            taken: Taken::default(),
            whole: None,
        };
        match class {
            Class::Offer => {
                let offer = [message.role(Role::Total), message.role(Role::Target)];
                told.fault = offer[0].and_then(|total| bad_total(protocol, total));
                let transfer = self.transfer(key, &mut told.taken);
                if transfer.over || transfer.offer != Some(offer) {
                    let touched = transfer.touched;
                    *transfer = Transfer {
                        offer: Some(offer),
                        touched,
                        ..Transfer::default()
                    };
                    let gone = self.pieces.let_go(&key.stream(), Ending::Superseded);
                    told.taken.ended.extend(gone);
                }
            }
            Class::Piece => self.piece(binding, key, &message, seen, &mut told),
            Class::End | Class::Abort => {
                let other = TransferKey {
                    from_low: !key.from_low,
                    ..key
                };
                let of = [key, other].into_iter().find(|key| {
                    (class == Class::Abort || key.from_low == seen.from_low)
                        && self.transfers.contains_key(key)
                });
                if let Some(key) = of {
                    self.transfer(key, &mut told.taken).over = true;
                }
            }
            Class::Answer | Class::EndAnswer | Class::AbortAnswer => {}
        }
        Some(told)
    }

    /// The transfer `key` names, met again now; one met for the first time
    /// makes room for itself when there is none.
    fn transfer(&mut self, key: TransferKey, taken: &mut Taken) -> &mut Transfer {
        if self.transfers.len() >= MAX_TRANSFERS && !self.transfers.contains_key(&key) {
            let oldest = self
                .transfers
                .iter()
                .min_by_key(|(_, t)| t.touched)
                .map(|(key, _)| *key);
            if let Some(oldest) = oldest {
                let _ = self.transfers.remove(&oldest);
                taken
                    .ended
                    .extend(self.pieces.let_go(&oldest.stream(), Ending::Evicted));
            }
        }
        let transfer = self.transfers.entry(key).or_default();
        transfer.touched = self.clock;
        transfer
    }

    /// Join the piece `message`.
    fn piece(
        &mut self,
        binding: &TransferBinding,
        key: TransferKey,
        message: &Message<'_, '_>,
        seen: &Sighting<'_>,
        told: &mut TransferMessage,
    ) {
        let protocol = &*binding.protocol;
        let transfer = self.transfer(key, &mut told.taken);
        // With no id to tell them apart, the piece at the front of a message is
        // the next one's when the last is over.
        let front = message.role(Role::Index).or(message.role(Role::Offset)) == Some(0);
        if transfer.over && front && message.role(Role::Id).is_none() {
            transfer.over = false;
            transfer.first_piece = None;
            let _ = self.pieces.let_go(&key.stream(), Ending::Superseded);
        }
        let transfer = self.transfer(key, &mut told.taken);
        let [total, target] = transfer.offer.unwrap_or_default();
        let total = message.role(Role::Total).or(total);
        let target = message.role(Role::Target).or(target);
        let offset = match place(protocol, message, total, transfer.first_piece) {
            Ok(offset) => offset,
            Err(why) => {
                told.fault = Some(why);
                return;
            }
        };
        if offset == 0 {
            transfer.first_piece = Some(message.chunk.len() as u64);
        }
        let part = Part {
            transfer: key.id,
            total,
            offset,
            last: message.role(Role::Last).is_some_and(|last| last != 0),
            chunk: message.chunk,
        };
        let mut taken = self.pieces.join(key.stream(), &part);
        let joined = taken.joined.take();
        taken.ended.splice(0..0, told.taken.ended.drain(..));
        told.fault = taken.unjoined.map(Fault::Unjoined);
        told.taken = taken;
        let Some(bytes) = joined else {
            return;
        };
        self.transfer(key, &mut told.taken).over = true;
        let key = match (&binding.keys, target) {
            (None, _) => Ok(String::from(seen.keyexpr)),
            (Some(_), None) => Err(NoKey::Unannounced),
            (Some(keys), Some(target)) => keys
                .key(target)
                .map(String::from)
                .ok_or(NoKey::TargetUnknown),
        };
        told.whole = Some(Whole { target, key, bytes });
    }
}

/// Why a message of `total` bytes cannot be moved by `protocol`.
fn bad_total(protocol: &TransferProtocol, total: u64) -> Option<Fault> {
    let why = match total {
        0 => Misplaced::EmptyTotal,
        total if total > protocol.total_max() => Misplaced::TotalPastMax,
        _ => return None,
    };
    Some(Fault::Unjoined(Unjoined::Misplaced(why)))
}

/// Where the piece `message` starts in a message of `total` bytes, where that
/// is known, whose first piece is `first` long, where that is.
fn place(
    protocol: &TransferProtocol,
    message: &Message<'_, '_>,
    total: Option<u64>,
    first: Option<u64>,
) -> Result<u64, Fault> {
    let misplaced = |why| Fault::Unjoined(Unjoined::Misplaced(why));
    let length = message.chunk.len() as u64;
    if let Some(why) = total.and_then(|total| bad_total(protocol, total)) {
        return Err(why);
    }
    if length == 0 {
        return Err(misplaced(Misplaced::EmptyChunk));
    }
    let index = message.role(Role::Index);
    let size = match (protocol.piece_size(), index) {
        (Some(PieceSize::Bytes(size)), _) => Some(size),
        (Some(PieceSize::First), Some(0)) => Some(first.unwrap_or(length)),
        (Some(PieceSize::First), _) => first,
        (None, _) => None,
    };
    let offset = match (message.role(Role::Offset), index, size) {
        (Some(offset), _, _) => Some(offset),
        (None, Some(index), Some(size)) => index.checked_mul(size),
        (None, _, _) => return Err(Fault::FirstPieceMissing),
    };
    let (Some(offset), Some(end)) = (offset, offset.and_then(|at| at.checked_add(length))) else {
        return Err(misplaced(Misplaced::TotalPastMax));
    };
    if let Some(size) = size {
        let last = message.role(Role::Last).is_some_and(|last| last != 0);
        if length > size || (length < size && !last && Some(end) != total) {
            return Err(Fault::PieceLength);
        }
    }
    if end > protocol.total_max() {
        return Err(misplaced(Misplaced::TotalPastMax));
    }
    if total.is_some_and(|total| end > total) {
        return Err(misplaced(Misplaced::PastTotal));
    }
    Ok(offset)
}
