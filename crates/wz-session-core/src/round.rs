// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls the rows of a session's tables are made through, as an engine names them
//! ([`RoundCalls`], [`PlaneCalls`]), and the drops under way of the rows the session took out of
//! its tables ([`RowReleases`]). A callback of the program never runs under the session's lock
//! (decision D8): a call is begun on its row's latch under the lock, the row kept where it lies
//! until the call ends (`docs/c-abi-architecture.md`, P11), and is ended once, with no lock held,
//! after the record was handed to it or refused.

use core::convert::Infallible;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::bounded::SeqsGrow;
use crate::declare::liveliness_sample::LivelinessSample;
use crate::reply_sink::ReplyRef;
use crate::session_tables::Presence;
use crate::sink::SampleRef;

/// A call begun on a row of the session's tables under its lock and ended once, with no lock
/// held, after the record was handed to it or refused.
pub trait RoundCall: Sized {
    /// End the call: `true` when it was the last call of a row undeclared while it ran, which
    /// the session's walk of its tables then lets go of.
    fn end(self) -> bool;
}

/// A call of a subscriber's callback, which a sample is handed to.
pub trait SampleCall: RoundCall {
    /// Hand `sample` to the row's callback.
    fn hand(&self, sample: &SampleRef<'_>);
}

/// A call of a liveliness subscriber's callback, which a token's appearance or retraction is
/// handed to.
pub trait TokenCall: RoundCall {
    /// Whether `other` is a call of the same row.
    fn same_row(&self, other: &Self) -> bool;

    /// Hand `sample` to the row's callback.
    fn hand(&self, sample: LivelinessSample<'_>);
}

/// A call of a get's callback, begun on the get's row as a reply was let through to it, which the
/// reply is handed to.
pub trait ReplyCall: RoundCall {
    /// Hand `reply` to the get's callback.
    fn hand(&self, reply: &ReplyRef<'_>);
}

/// What a declaration watch is told.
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
    /// The watch was owed events there was no room for.
    Lost,
}

/// One event a declaration watch is handed; what it borrows lives for the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclEvent<'a> {
    /// What it tells.
    pub kind: DeclEventKind,
    /// The id of the declaration, for a declaration and a retraction; how many events were lost,
    /// for a loss.
    pub id: u64,
    /// The key of a declaration, and of the declaration a retraction retracts where the peer's
    /// table kept it; empty for the others.
    pub keyexpr: &'a str,
    /// The zenoh id of the peer it came from, as its link's handshake gave it, when it names one.
    pub peer: Option<&'a [u8]>,
}

/// The calls an engine's rows are made through, in the engine's own types, as the rows of its
/// tables begin them, and the policy of storage its tables are of. A kind of row the build keeps
/// none of has the call [`Infallible`], of which none is ever made. This crate's features are
/// unified across the workspace and the engine's are not, so the kinds follow the engine's build
/// through these types and not a feature of this crate.
pub trait RoundCalls: 'static {
    /// A call of a subscriber's callback.
    type Subscriber: SampleCall;
    /// A call of a liveliness subscriber's callback.
    type Liveliness: TokenCall;
    /// A call of a queryable's callback.
    type Queryable: RoundCall;
    /// A call of a get's callback.
    type Get: ReplyCall;
    /// The policy of storage the planes' plain tables are of: the lent policy where the session's
    /// open lends or places their rows, and the on-use policy where each takes its rows at its
    /// first value ([`Taken::AtFirstUse`](crate::bounded::Taken::AtFirstUse)).
    type TablePolicy: SeqsGrow;
}

/// The records a delivery of one thread holds at once: the most one message makes, a token's
/// appearance or retraction held for the liveliness subscribers and, as a record of its own, for
/// the declaration watches. Such a delivery takes no further message while it holds one, and the
/// sources that write records unasked write one a delivery.
pub const ONE_THREAD_RECORDS: usize = 2;

/// What the session's planes are made of in an engine's own types beyond the calls of its rows:
/// whether the session's own queryables answer its gets, and the locks the planes keep their state
/// and their queues under. The query plane ([`crate::query_plane`]) reads them.
pub trait PlaneCalls: RoundCalls {
    /// Whether the session's own queryables answer a get of the session on the thread that holds
    /// the session's lock: the query plane notes the calls the get begins.
    type LocalAnswers: Presence;
    /// The locks of the planes' state and of the queues every delivery looks at
    /// ([`Queued`](crate::plane_lock::Queued)).
    type Queues: crate::plane_lock::LockFamily;
    /// Where the plane keeps what a reply to a query its programs keep is built from
    /// ([`KeptAnswers`](crate::query_plane::KeptAnswers)).
    type Keeps: crate::query_plane::KeptAnswers;
}

impl RoundCall for Infallible {
    fn end(self) -> bool {
        match self {}
    }
}

impl SampleCall for Infallible {
    fn hand(&self, _sample: &SampleRef<'_>) {
        match *self {}
    }
}

impl TokenCall for Infallible {
    fn same_row(&self, _other: &Self) -> bool {
        match *self {}
    }

    fn hand(&self, _sample: LivelinessSample<'_>) {
        match *self {}
    }
}

impl ReplyCall for Infallible {
    fn hand(&self, _reply: &ReplyRef<'_>) {
        match *self {}
    }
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
