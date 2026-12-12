// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one door every move of the subscribers' rows and of the key gate passes through: the
//! epoch a sample's match cache is read under and the readers told of the rows apart from the
//! tables (`RowsPublished`) are moved by the same call, so a move that reaches one reaches both.
//! Their fields are this module's alone: the tables cannot move the epoch without telling, nor
//! tell without moving the epoch.

use core::ptr::NonNull;

use super::RowsPublished;

/// The epoch of the subscribers' rows and where their moves are told.
pub(super) struct RowsDoor<Pub> {
    /// Moves with every row a peer's message may reach written or going, and with every key gate
    /// that replaces another ([`crate::pubsub::LocalSubscribers::epoch`]).
    epoch: u64,
    /// Where the rows are told: no one until the session names where
    /// ([`super::SessionTables::publish_rows_to`]).
    published: Pub,
}

impl<Pub: Default> RowsDoor<Pub> {
    /// No move yet, told to no one.
    pub(super) fn new() -> Self {
        Self {
            epoch: 0,
            published: Pub::default(),
        }
    }
}

impl<Pub> RowsDoor<Pub> {
    /// The epoch the rows stand at.
    #[inline]
    pub(super) const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The subscriber's row at `place` of the one table of entities was written at `row`.
    pub(super) fn written<Row>(&mut self, place: usize, row: NonNull<Row>)
    where
        Pub: RowsPublished<Row>,
    {
        self.epoch = self.epoch.wrapping_add(1);
        if Pub::TOLD {
            self.published.written(place, row);
        }
    }

    /// The row at `place` of the one table of entities goes: told before its slot is touched,
    /// where it is a row the readers apart from the tables read (`read_apart`, a subscriber's).
    pub(super) fn going<Row>(&mut self, place: usize, read_apart: bool)
    where
        Pub: RowsPublished<Row>,
    {
        self.epoch = self.epoch.wrapping_add(1);
        if Pub::TOLD && read_apart {
            self.published.withdrawn(place);
        }
    }

    /// A key gate that admits a peer's message without asking anything of it (`open`), or one
    /// that asks, replaces the one before it.
    pub(super) fn gated<Row>(&mut self, open: bool)
    where
        Pub: RowsPublished<Row>,
    {
        self.epoch = self.epoch.wrapping_add(1);
        self.published.gated(open);
    }

    /// Tell `to` from here on, and no one told before.
    pub(super) fn publish_to(&mut self, to: Pub) {
        self.published = to;
    }
}
