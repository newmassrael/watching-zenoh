// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's planes are made of, as an engine names it ([`RoundCalls`], [`PlaneCalls`]), and the drops under way of the rows the session took out of
//! its tables ([`RowReleases`]). A callback of the program never runs under the session's lock
//! (decision D8): a call is begun on its row's latch under the lock, the row kept where it lies
//! until the call ends (`docs/c-abi-architecture.md`, P11), and is ended once, with no lock held,
//! after the record was handed to it or refused.

use core::sync::atomic::{AtomicUsize, Ordering};

use crate::bounded::SeqsGrow;

/// What a declaration watch is told.
// A byte, so that zero is its first kind and a place of zero bytes holds a valid one.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclEventKind {
    /// A peer declared an entity.
    Declared,
    /// A peer held a declaration when the watch was declared: told in the watch's catch-up, ahead
    /// of every live event.
    Initial,
    /// A peer retracted the entity it had declared.
    Undeclared,
    /// A peer has sent every declaration it held when its link came up.
    Synced,
    /// The watch was owed events there was no room for, or that no row was kept of.
    Lost,
    /// The peers held declarations the engine keeps no row of as the watch was caught up.
    Missed,
}

// SAFETY: the kind is one byte (`repr(u8)`) whose zero is its first variant, and holds nothing to
// give back.
unsafe impl crate::bounded::ZeroEmpty for DeclEventKind {}
const _: () = assert!(DeclEventKind::Declared as u8 == 0);

/// One event a declaration watch is handed; what it borrows lives for the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclEvent<'a> {
    /// What it tells.
    pub kind: DeclEventKind,
    /// The id of the declaration, for a declaration and a retraction; how many events were lost,
    /// for a loss, and at least how many declarations are missed.
    pub id: u64,
    /// The key of a declaration, and of the declaration a retraction retracts where the peer's
    /// table kept it; empty for the others.
    pub keyexpr: &'a str,
    /// The zenoh id of the peer it came from, as its link's handshake gave it, when it names one.
    pub peer: Option<&'a [u8]>,
}

/// The policy of storage an engine's planes are of. This crate's features are unified across the
/// workspace and the engine's are not, so the policy follows the engine's build through this type
/// and not a feature of this crate.
pub trait RoundCalls: 'static {
    /// The policy of storage the planes' plain tables are of: the lent policy where the session's
    /// open lends or places their rows.
    type TablePolicy: SeqsGrow;
}

/// What the session's planes are made of in an engine's own types beyond their storage: the locks
/// they keep their state and their queues under. The query plane ([`crate::query_plane`]) reads
/// them.
pub trait PlaneCalls: RoundCalls {
    /// The locks of the planes' state and of the queues every delivery looks at
    /// ([`Queued`](crate::plane_lock::Queued)).
    type Queues: crate::plane_lock::LockFamily;
}

/// The drops under way of the rows the session took out of its tables ([`Self::releasing`]): an
/// undeclaration that waits for its row reads that none is under way ([`Self::settled`]).
#[derive(Debug, Default)]
pub struct RowReleases {
    /// The rows taken out of their tables whose drop has not ended ([`Releasing`]).
    dropping: AtomicUsize,
}

impl RowReleases {
    /// No drop under way.
    pub const fn new() -> Self {
        Self {
            dropping: AtomicUsize::new(0),
        }
    }

    /// Count the drop of a row the session took out of its tables, under its lock, as under way
    /// until what this hands back is dropped, after the row was.
    pub fn releasing(&self) -> Releasing<'_> {
        self.dropping.fetch_add(1, Ordering::AcqRel);
        Releasing { releases: self }
    }

    /// Whether no drop of a row the session took out of its tables is under way: what an
    /// undeclaration that waits for its row reads once the row left its table.
    pub fn settled(&self) -> bool {
        self.dropping.load(Ordering::Acquire) == 0
    }
}

/// The drop of a row the session took out of its tables, under way until this is dropped, which
/// its taker does once the row was dropped ([`RowReleases::releasing`]).
pub struct Releasing<'r> {
    releases: &'r RowReleases,
}

impl Drop for Releasing<'_> {
    fn drop(&mut self) {
        self.releases.dropping.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests;
