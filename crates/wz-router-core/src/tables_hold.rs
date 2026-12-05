// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a router's tables are held in and shared through, named by the engine that runs the router.
//!
//! The `routing-table-sharing` policy chooses how the faces that route by the tables and the
//! writers that change them share them: one reader-writer lock round them (`rwlock`, upstream's),
//! or published versions a reader holds by its count while a writer drafts the next
//! (`snapshot`). How a version is published and when a replaced one is freed is the engine's (a
//! host has an atomic pointer swap and threads to wait on), so the forwarder reads and writes its
//! tables through this contract and the engine names the holder that keeps it.

use alloc::string::String;
use core::ops::{Deref, DerefMut};
use core::time::Duration;

use wz_session_core::policy::RoutingTableSharing;

/// A write of the tables that ends by being made seen.
pub trait Publish {
    /// End the write and make it seen by every read that starts after: a write dropped without
    /// this may be abandoned, and is under `snapshot`, where its draft is never seen by a reader.
    fn publish(self);
}

/// What a router's tables `T` are held in, in the form a `routing-table-sharing` value names.
/// `'static`: a holder owns the tables it holds, and a forwarder over it is `'static` when its
/// faces are.
pub trait TablesHold<T>: Sized + 'static {
    /// The tables held for reading, until it is dropped.
    type Read<'a>: Deref<Target = T>
    where
        Self: 'a;

    /// The tables held for writing, alone among the writers, until it is published or dropped.
    type Write<'a>: DerefMut<Target = T> + Publish
    where
        Self: 'a;

    /// The writers kept out, and only them, until it is dropped.
    type BetweenWrites<'a>
    where
        Self: 'a;

    /// The holder of `tables`, in the form `sharing` names.
    fn new(tables: T, sharing: RoutingTableSharing) -> Self;

    /// The value of the policy the holder was made with.
    fn sharing(&self) -> RoutingTableSharing;

    /// The tables for reading. A thread that holds a read may take another, which reads the same
    /// tables.
    fn read(&self) -> Self::Read<'_>;

    /// [`Self::read`] for a thread that holds no read and takes one per message: under `rwlock`
    /// the reader queues behind a writer that has waited `longer_than`, so that the faces' reads
    /// cannot keep a writer out for as long as they route.
    fn read_behind_a_writer_waiting(&self, longer_than: Duration) -> Self::Read<'_>;

    /// The writers kept out and the readers let in: for a step that must come between two writes
    /// and never inside one. A thread that holds the tables for writing must not take it.
    fn between_writes(&self) -> Self::BetweenWrites<'_>;

    /// The tables for writing, alone among the writers.
    fn write(&self) -> Self::Write<'_>;

    /// Wait until no reader holds tables that a publish before this call replaced: what a write
    /// took out of the tables is then out of every reader's sight. A thread that holds a read must
    /// not call it.
    fn synchronize(&self);

    /// What the holder's lock is doing now, for the report of a loop that stopped. Read without
    /// taking a lock, so it is never a decision.
    fn contention_text(&self) -> String;
}
