// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The PARTS of an endpoint from the heap: the protocol read from its description and the slots of
//! the messages it holds at once, for an owner that makes an endpoint of a text.
//!
//! An endpoint allocates nothing and borrows these. They are made once, when it is, and let go
//! once, after it, so both are built here for size rather than in each owner.

use alloc::boxed::Box;
use alloc::vec::Vec;

use wz_session_core::bounded::{heap_box, heap_rows};

use super::{LastWord, ListenerSlot, MessageSlot, PlaceSlot, ReceiverSlot, Storage};
use crate::json_doc::DocError;
use crate::transfer_plan::{Class, To, TransferPlan};
use crate::transfer_protocol::TransferProtocol;

/// The most nodes the pieces of one message put to the key are told apart by: as many as a session
/// has links.
const LISTENERS: usize = 64;

/// What an endpoint borrows but the room of the messages it receives.
pub struct Parts<'w> {
    /// The protocol its plan is of.
    pub protocol: TransferProtocol,
    messages: Vec<Option<MessageSlot<'w>>>,
    receivers: Vec<Option<ReceiverSlot>>,
    last_words: Vec<Option<LastWord>>,
    listeners: Vec<ListenerSlot>,
    places: Vec<PlaceSlot>,
}

impl<'w> Parts<'w> {
    /// The protocol `text` describes, and slots for as many messages sent, receivers of them and
    /// messages received at once.
    #[inline(never)]
    pub fn read(
        text: &str,
        messages: usize,
        receivers: usize,
        places: usize,
    ) -> Result<Box<Self>, DocError> {
        let mut parts = heap_box(|| Self {
            protocol: TransferProtocol::NOTHING,
            messages: Vec::new(),
            receivers: Vec::new(),
            last_words: Vec::new(),
            listeners: Vec::new(),
            places: Vec::new(),
        })?;
        parts.messages = free_slots(messages)?;
        parts.receivers = free_slots(receivers)?;
        parts.last_words = free_slots(receivers)?;
        parts.places = free_slots(places)?;
        // The protocol is read where it stays.
        parts.protocol.parse_in(text)?;
        let piece = parts.protocol.plan().class(Class::Piece).map(|row| row.to);
        if piece == Some(To::Key) {
            parts.listeners = free_slots(messages.saturating_mul(LISTENERS))?;
        }
        Ok(parts)
    }

    /// The plan and the storage of an endpoint whose messages received lie in `room`.
    pub fn lend<'s>(&'s mut self, room: &'s mut [u8]) -> (TransferPlan<'s>, Storage<'s, 'w>) {
        let storage = Storage {
            messages: &mut self.messages,
            receivers: &mut self.receivers,
            last_words: &mut self.last_words,
            listeners: &mut self.listeners,
            places: &mut self.places,
            room,
        };
        (self.protocol.plan(), storage)
    }

    /// Let the parts go: their drop, one body here.
    #[inline(never)]
    pub fn release(self: Box<Self>) {}
}

/// `count` slots that hold nothing.
fn free_slots<T: Default>(count: usize) -> Result<Vec<T>, DocError> {
    let mut slots = heap_rows(count)?;
    slots.resize_with(count, T::default);
    Ok(slots)
}
