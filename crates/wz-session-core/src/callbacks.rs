// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callbacks an ABI hands its session, typed by the ABI (`docs/design/one-call-path.md`,
//! section 6.3). A row of the session's tables holds the ABI's own callback, and a delivery calls
//! it as a function item: the one call through a pointer left is the program's own function, as in
//! zenoh-pico (`vendor/zenoh-pico/src/session/subscription.c` @
//! `sub_info->_callback(&sample, sub_info->_arg);`).

use crate::decl_watch::DeclWatchEvent;
use crate::declare::liveliness_sample::LivelinessSample;
use crate::query_sink::{QueryRow, ShownQuery};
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

    /// Hand the callback a stretch of samples of one key: each sample `next` writes over `sample`, until
    /// `next` answers that it wrote none. `sample` says the key and nothing else to go by before the first,
    /// and each may differ from the one before in any part but the key. What a callback does once a sample
    /// beside the program's own call, a sink that can does once a stretch.
    #[inline]
    fn hand_each<'s>(
        &self,
        sample: &mut SampleRef<'s>,
        shows_timestamp: bool,
        mut next: impl SampleStretch<'s>,
    ) where
        Self: Sized,
    {
        while next.next(sample) {
            self.hand(sample, shows_timestamp);
            if !next.more() {
                break;
            }
        }
    }
}

/// The samples of a stretch ([`SampleCallback::hand_each`]), each written over the one before it.
// A trait, and no closure: a closure is laid in a loop or called from it as the compiler weighs it,
// and one more thing it did once put the step of every sample behind a call.
pub trait SampleStretch<'s> {
    /// Write the next sample over `sample`, the one handed last if any was: whether there was one. Answered no,
    /// it is not asked again. One that is asked of every sample of a run is `#[inline(always)]`.
    fn next(&mut self, sample: &mut SampleRef<'s>) -> bool;

    /// The sample written last was handed: whether another may follow it, asked before
    /// [`Self::next`] is. Answered no, neither is asked again. Between two samples the stretch's
    /// host does what its links are owed by the clock. Defaults to asking [`Self::next`] alone.
    #[inline(always)]
    fn more(&mut self) -> bool {
        true
    }

    /// [`Self::next`] by a call: one body for every callback whose loop is not the one a stretch is
    /// made for.
    #[inline(never)]
    fn next_apart(&mut self, sample: &mut SampleRef<'s>) -> bool {
        self.next(sample)
    }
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
    fn ask(&self, query: &impl ShownQuery, row: QueryRow, queryable: EntityId);
}

// The queryable callback of a set whose build answers no query: no row holds one, so none is made.
impl QueryableCallback for core::convert::Infallible {
    fn ask(&self, _query: &impl ShownQuery, _row: QueryRow, _queryable: EntityId) {
        match *self {}
    }
}

/// A get's callback as its row of the session holds it: handed each reply any leg of the get
/// delivers, and let go of at the get's end, which its drop is, once, after its last call. Called
/// through a shared borrow, from any thread and at any depth, as a [`SampleCallback`] is.
pub trait GetCallback: Send + Sync {
    /// Hand `reply` to the callback, its timestamp shown only when `shows_timestamp`: the reply
    /// is lent as it lies, and a callback not to see its timestamp leaves it out, as a
    /// [`SampleCallback`] does.
    fn hand(&self, reply: &ReplyRef<'_>, shows_timestamp: bool);
}

// The get callback of a set whose build asks no query: no row holds one, so none is made.
impl GetCallback for core::convert::Infallible {
    fn hand(&self, _reply: &ReplyRef<'_>, _shows_timestamp: bool) {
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

#[cfg(test)]
mod tests {
    use super::{SampleCallback, SampleStretch};
    use crate::sample_kind::SampleKind;
    use crate::sink::SampleRef;
    use std::sync::Mutex;
    use std::vec::Vec;

    /// A callback that keeps the payload of each sample it is handed.
    struct Heard(Mutex<Vec<Vec<u8>>>);

    impl SampleCallback for Heard {
        fn hand(&self, sample: &SampleRef<'_>, _shows_timestamp: bool) {
            self.0.lock().unwrap().push(sample.payload.to_vec());
        }
    }

    /// A stretch of these payloads.
    struct Rest<'p>(&'p [&'p [u8]]);

    impl<'s, 'p: 's> SampleStretch<'s> for Rest<'p> {
        fn next(&mut self, sample: &mut SampleRef<'s>) -> bool {
            let Some((payload, rest)) = self.0.split_first() else {
                return false;
            };
            sample.payload = payload;
            self.0 = rest;
            true
        }
    }

    /// The provided body asks for no sample past the one a stretch says is its last. Turned red by a
    /// body that asks for one more to learn that none follows.
    #[test]
    fn a_stretch_that_says_its_last_was_handed_is_asked_for_no_other() {
        struct Told<'p>(&'p [&'p [u8]]);

        impl<'s, 'p: 's> SampleStretch<'s> for Told<'p> {
            fn next(&mut self, sample: &mut SampleRef<'s>) -> bool {
                let (payload, rest) = self.0.split_first().expect("asked only while more follow");
                sample.payload = payload;
                self.0 = rest;
                true
            }

            fn more(&mut self) -> bool {
                !self.0.is_empty()
            }
        }

        let heard = Heard(Mutex::new(Vec::new()));
        let payloads: [&[u8]; 2] = [b"a", b"bb"];
        let mut sample = SampleRef::new(
            "demo/run",
            b"unsaid",
            SampleKind::Put,
            crate::reliability::Reliability::Reliable,
        );
        heard.hand_each(&mut sample, true, Told(&payloads));
        assert_eq!(*heard.0.lock().unwrap(), payloads);
    }

    /// A callback that hands each sample alone is handed every sample of a stretch by the provided
    /// body, in order, and none of a stretch that writes none. Turned red by a sample handed before the
    /// stretch wrote one, or by a stretch that stops after its first.
    #[test]
    fn a_stretch_is_handed_each_sample_by_the_provided_body() {
        let heard = Heard(Mutex::new(Vec::new()));
        let payloads: [&[u8]; 3] = [b"a", b"bb", b"ccc"];
        let mut sample = SampleRef::new(
            "demo/run",
            b"unsaid",
            SampleKind::Put,
            crate::reliability::Reliability::Reliable,
        );
        heard.hand_each(&mut sample, true, Rest(&payloads));
        assert_eq!(*heard.0.lock().unwrap(), payloads);
        heard.0.lock().unwrap().clear();
        heard.hand_each(&mut sample, true, Rest(&[]));
        assert!(heard.0.lock().unwrap().is_empty(), "none is written");
    }
}
