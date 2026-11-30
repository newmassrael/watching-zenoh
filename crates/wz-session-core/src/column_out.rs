// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! What a subscriber's machine, held by its engine as a column of the subscriber's row, hands on
//! once the session's lock is let go ([`ColumnOut`]): a record the machine holds, handed to the
//! subscriber's callback where it lies; a hole, told to its miss listeners; a get it asks. The
//! session's round keeps each as a record of no bytes, so what the machine hands on keeps one order
//! with the samples of the round ([`crate::round`]).

use crate::sample::EntityGlobalId;

/// Where a get a subscriber's machine asks is asked.
#[derive(Clone, Copy, Debug)]
pub enum AskOn {
    /// The subscriber's history: every cache of its key.
    History,
    /// One source's cache.
    Source(EntityGlobalId),
    /// The key of the entry walked, a liveliness token's own: asked by the walk's caller as the
    /// walk returns, while the entry is still lent, and never held for a later round.
    Entry,
}

/// A get a subscriber's machine asks: where, the range of sequence numbers it asks for (none for a
/// history get), and the tag its replies and its end are walked with.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    /// The tag the get's replies and its end carry back.
    pub tag: u64,
    /// Where it is asked.
    pub on: AskOn,
    /// The first sequence number asked for, and the last when bounded; `None` for a history get.
    pub range: Option<(u32, Option<u32>)>,
}

/// One thing a subscriber's machine hands on after the session's lock, in the order it staged it.
#[derive(Clone, Copy, Debug)]
pub enum ColumnOut {
    /// The record the machine holds at this place of its span, handed to the subscriber's
    /// callback where it lies: the machine keeps it until it is handed.
    Held(usize),
    /// A hole: `nb` samples of `source` were lost.
    Miss {
        /// The publisher.
        source: EntityGlobalId,
        /// How many.
        nb: u32,
    },
    /// A get to ask.
    Ask(Ask),
}
