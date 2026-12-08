// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callbacks an ABI hands its session, typed by the ABI (`docs/design/d3-one-call-path.md`,
//! section 6.3). A row of the session's tables holds the ABI's own callback, and a delivery calls
//! it as a function item: the one call through a pointer left is the program's own function, as in
//! zenoh-pico (`vendor/zenoh-pico/src/session/subscription.c` @
//! `sub_info->_callback(&sample, sub_info->_arg);`).

use crate::decl_watch::DeclWatchEvent;
use crate::declare::liveliness_sample::LivelinessSample;
use crate::query_sink::{QueryRef, QueryRow};
use crate::reply_sink::ReplyRef;
use crate::sink::SampleRef;
use crate::wire_id::EntityId;

/// A subscriber's callback as a row of the session holds it. It is called through a shared borrow,
/// from any thread and at any depth, a call from inside itself included, and is let go of by its
/// drop, once, after its last call.
pub trait SampleCallback: Send + Sync {
    /// Hand `sample` to the callback, its timestamp shown only when `shows_timestamp`: the
    /// sample is lent as it lies, and a callback not to see its timestamp leaves it out.
    fn hand(&self, sample: &SampleRef<'_>, shows_timestamp: bool);
}

/// A liveliness subscriber's callback as a row of the session holds it: told each token a peer
/// declares on its key and each it retracts, called and let go of as a [`SampleCallback`] is.
pub trait LivelinessCallback: Send + Sync {
    /// Hand `sample`, the change of one token, to the callback.
    fn hand(&self, sample: LivelinessSample<'_>);
}

// The liveliness callback of a set whose build keeps no liveliness subscriber: no row holds one,
// so none is made.
impl LivelinessCallback for core::convert::Infallible {
    fn hand(&self, _sample: LivelinessSample<'_>) {
        match *self {}
    }
}

/// A queryable's callback as a row of the session holds it: handed each query it answers with the
/// query's row, by which it answers the query and keeps it, called and let go of as a
/// [`SampleCallback`] is.
pub trait QueryableCallback: Send + Sync {
    /// Hand `query` to the callback, with `row`, the name its engine answers and keeps it by, and
    /// `queryable`, the id the session declared the queryable under, which its replies name as
    /// upstream's dispatch hands each queryable its own (`zenoh/src/api/session.rs` @
    /// `query.eid = eid;`).
    fn ask(&self, query: &QueryRef<'_>, row: QueryRow, queryable: EntityId);
}

// The queryable callback of a set whose build answers no query: no row holds one, so none is made.
impl QueryableCallback for core::convert::Infallible {
    fn ask(&self, _query: &QueryRef<'_>, _row: QueryRow, _queryable: EntityId) {
        match *self {}
    }
}

/// A get's callback as its row of the session holds it: handed each reply any leg of the get
/// delivers, and let go of at the get's end, which its drop is, once, after its last call. Called
/// through a shared borrow, from any thread and at any depth, as a [`SampleCallback`] is.
pub trait GetCallback: Send + Sync {
    /// Hand `reply` to the callback.
    fn hand(&self, reply: &ReplyRef<'_>);
}

// The get callback of a set whose build asks no query: no row holds one, so none is made.
impl GetCallback for core::convert::Infallible {
    fn hand(&self, _reply: &ReplyRef<'_>) {
        match *self {}
    }
}

/// A matching listener's callback as a row of the session holds it: told whether anything its
/// entity's write filter counts matches, each time that changes, and let go of once, after its
/// last call. Its calls never overlap, and it is called from any thread and from inside itself.
pub trait MatchingCallback: Send + Sync {
    /// Tell the callback whether anything matches now.
    fn tell(&self, matching: bool);
}

/// A declaration watch's callback as a row of the session holds it: handed what the peers of the
/// session declare and retract, never under a lock of the session's, so it may call back into the
/// session. With more than one link its calls may come from more than one thread, one at a time;
/// it is let go of by its drop, once, after its last call.
pub trait DeclWatchCallback: Send + Sync {
    /// Hand `event` to the callback.
    fn hand(&self, event: DeclWatchEvent<'_>);
}

impl DeclWatchCallback for core::convert::Infallible {
    fn hand(&self, _event: DeclWatchEvent<'_>) {
        match *self {}
    }
}

/// The callbacks one ABI hands its session: the type of each kind a row of the session holds.
/// A build instantiates its session with one set, so a callback is erased once, at the program's
/// edge, and nowhere inside the library.
pub trait AbiCallbacks: 'static {
    /// A subscriber's.
    type Sample: SampleCallback;
    /// A liveliness subscriber's: [`core::convert::Infallible`] for a set whose build keeps none.
    type Liveliness: LivelinessCallback;
    /// A matching listener's.
    type Matching: MatchingCallback;
    /// A queryable's: [`core::convert::Infallible`] for a set whose build answers no query.
    type Queryable: QueryableCallback;
    /// A get's: [`core::convert::Infallible`] for a set whose build asks no query.
    type Reply: GetCallback;
    /// A declaration watch's: [`core::convert::Infallible`] for a set whose build watches none.
    type DeclWatch: DeclWatchCallback;
}

/// What "inside a callback" means to an engine, as the thread asking sees one engine's deliveries.
///
/// A retraction that waits for the callback it retracts to be let go of must not wait where the
/// call it waits for may be below it on its own stack, or may itself be waiting for this thread:
/// that is a thread inside a delivery of the same engine, and only there can the wait close a
/// cycle. A callback of another engine is no delivery of this one, so a retraction made inside it
/// waits; skipping the wait there would hand the program back a callback still running. Every
/// engine answers the one question the same way, whatever it keeps to answer it.
pub trait EngineDeliveries {
    /// Whether this thread delivers for this engine now: a callback the engine hands out (a
    /// sample, a liveliness change, a query, a reply, a matching status) runs below on its stack,
    /// or the engine hands one out from there. An undeclaration of the engine made where this holds
    /// does not wait for a call of its callback to end.
    fn delivers_here(&self) -> bool;
}

/// What a periodic job an engine holds does each time it is due, and whether it goes on: `false`
/// ends it. Letting the job go is its drop, which its holder runs once, with no lock held
/// (`held_tick`).
pub trait PeriodicJob {
    /// Run the job once: whether it goes on.
    fn call(&self) -> bool;
}
