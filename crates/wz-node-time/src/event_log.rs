// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's event log: one [`EventRing`] that the code of the node writes events into, stamped
//! with the node clock (the observation plane's ring of fixed-size records), over the slots its
//! owner lends it. The process's log is the one [`crate::instruments`] holds, which carves its
//! slots from the process's block when it opens.
//!
//! The ring is written by one producer at a time. A node has many threads that may have something
//! to say, so the producers take a lock between them; nothing waits on a reader, and the lock is
//! held for the few stores of one record. A reader needs no lock: it reads the ring through an
//! [`Observer`], and several can read at once.
//!
//! The ring holds as many records as the slots it is lent, which its owner sizes from the
//! `SLOTS` limit, of `EVENT_RECORD_ARGS` integers each; what a full ring gives up is the
//! `event-ring-full` policy.
//!
//! An event is a source, a level and up to `EVENT_RECORD_ARGS` integers. It carries no text: the
//! format it is read with is a constant the reader holds, keyed by the source, so a record costs a
//! few words and nothing is formatted on the node.

use wz_host_sync::Mutex;

use wz_session_core::caps::EVENT_RECORD_ARGS;
use wz_session_core::event_ring::{EventRing, FullPolicy, Observer, Pushed, Read, RingRefused};
use wz_session_core::policy::{EventRingFull, SessionPolicy};

use crate::node_clock::NodeHlc;

/// What the library itself writes into the log, as opposed to the program.
///
/// A program numbers its own sources and its own levels. The library's events are told apart by a
/// source from [`LIBRARY_SOURCE_BASE`](library::LIBRARY_SOURCE_BASE) up and by
/// [`LIBRARY_LEVEL`](library::LIBRARY_LEVEL), so a program keeps its own
/// numbers below the base, and a reader that filters by level keeps level 255 when it wants to
/// see what the node says about itself. Each source below is a constant of the reader's format:
/// what its integers mean is written beside it, and a source is assigned once and never reused.
pub mod library {
    /// The first source number the library uses. A program's sources are below it.
    pub const LIBRARY_SOURCE_BASE: u16 = 0xFF00;
    /// The level of every event the library writes.
    pub const LIBRARY_LEVEL: u8 = 255;
    /// A supervised checkpoint missed its deadline. One integer: the checkpoint's number.
    pub const SUPERVISION_EXPIRED: u16 = LIBRARY_SOURCE_BASE;
    /// A host's secure-channel listener took a connection and ended it without a stream. Two
    /// integers: why (`0` a peer that stalled past the accept budget, `1` the arena or the key
    /// store had no room, `2` any other failure or refusal), and the channel's own code (`0` for
    /// a stall, otherwise the negative Mbed TLS or PSA code as a 32-bit word, or `0` where the
    /// failure has none).
    pub const TLS_HANDSHAKE_DROPPED: u16 = LIBRARY_SOURCE_BASE + 1;
    /// Samples of a message whose payload is no instance of its instance key were dropped. Three
    /// integers: why the one that carries the report was (`0` its payload is not a message of the
    /// schema, `1` a key field with presence is absent, `2` a key value is in no list), which key
    /// field (`0` for the first reason), and how many were dropped since the last report.
    pub const INSTANCE_KEY_DROPPED: u16 = LIBRARY_SOURCE_BASE + 2;
}

/// One slot of an event log: a run of these is what its owner lends it.
pub type Slot = wz_session_core::event_ring::Slot<EVENT_RECORD_ARGS>;

/// One event as a reader gets it.
pub type Record = wz_session_core::event_ring::Record<EVENT_RECORD_ARGS>;

/// What a read of the log found.
pub type LogRead = Read<EVENT_RECORD_ARGS>;

/// The `event-ring-full` policy as the ring states it.
pub const fn full_policy(policy: EventRingFull) -> FullPolicy {
    match wz_session_core::policy_binding::in_build(policy) {
        EventRingFull::OverwriteOldest => FullPolicy::OverwriteOldest,
        EventRingFull::DropNewest => FullPolicy::DropNewest,
    }
}

/// An event log over the slots `'s` its owner lent it.
pub struct EventLog<'s> {
    ring: EventRing<'s, EVENT_RECORD_ARGS>,
    /// Orders the producers: at most one writes the ring at a time.
    producers: Mutex<()>,
    /// Orders the consumers, of which the ring may have one.
    consumers: Mutex<()>,
}

impl<'s> EventLog<'s> {
    /// An empty log over `slots`, every one of which is empty, whose ring gives up what `policy`
    /// says when it is full. Refused as the ring refuses slots ([`EventRing::new`]).
    pub const fn new(slots: &'s [Slot], policy: FullPolicy) -> Result<Self, RingRefused> {
        match EventRing::new(slots, policy) {
            Ok(ring) => Ok(Self {
                ring,
                producers: Mutex::new(()),
                consumers: Mutex::new(()),
            }),
            Err(refused) => Err(refused),
        }
    }

    /// An empty log over `slots` whose ring gives up, when it is full, what the `event-ring-full`
    /// policy of `policy` says, `policy` being the snapshot of the scope the log belongs to.
    pub const fn of_policy(slots: &'s [Slot], policy: &SessionPolicy) -> Result<Self, RingRefused> {
        Self::new(slots, full_policy(policy.event_ring_full()))
    }

    /// How many records the log holds at most: the slots it was lent.
    pub const fn capacity(&self) -> usize {
        self.ring.capacity()
    }

    /// Record an event at `timestamp` (an NTP64 word from the node clock, or `0` where the node
    /// has none). `args` beyond `EVENT_RECORD_ARGS` are ignored.
    pub fn emit_at(&self, level: u8, source: u16, timestamp: u64, args: &[u64]) -> Pushed {
        let _one_at_a_time = self.producers.lock();
        // SAFETY: the lock is held for the whole life of the producer, so there is never another.
        let mut producer = unsafe { self.ring.producer() };
        producer.push(level, source, timestamp, args)
    }

    /// Record an event stamped by `clock`. A node with no clock, or one that does not know the
    /// date, records the event with time `0` and does not lose it.
    pub fn emit(&self, clock: &NodeHlc, level: u8, source: u16, args: &[u64]) -> Pushed {
        let timestamp = clock.stamp().map_or(0, |stamp| stamp.time);
        self.emit_at(level, source, timestamp, args)
    }

    /// Record an event stamped with the time `clock` reads now, for a caller that has no node
    /// clock to hand (a C program, whose doors pass [`process_clock`]). A clock that does not know
    /// the date records time `0`, and the event is not lost.
    ///
    /// This is a plain reading and not a stamp of the hybrid logical clock: events are ordered by
    /// their sequence number within a ring, and the time is for the reader's eye. The log holds no
    /// clock of its own and names no global one: the caller says which time the event carries, so
    /// two logs in one process can carry two clocks' times, and a test hands in a clock it moves.
    pub fn emit_from(
        &self,
        clock: &impl wz_session_core::epoch::EpochSource,
        level: u8,
        source: u16,
        args: &[u64],
    ) -> Pushed {
        self.emit_at(level, source, stamp_from(clock), args)
    }

    /// A handle to read the log through and to count with.
    pub fn observer(&self) -> Observer<'_, EVENT_RECORD_ARGS> {
        self.ring.observer()
    }

    /// Read what is there for the one consumer, freeing it, until nothing is left, and hand each
    /// result to `each`. Under `drop-newest` this is what makes room.
    pub fn drain(&self, mut each: impl FnMut(LogRead)) {
        let _one_at_a_time = self.consumers.lock();
        // SAFETY: the lock is held for the whole life of the consumer.
        let mut consumer = unsafe { self.ring.consumer() };
        loop {
            match consumer.poll() {
                Read::Empty => return,
                read => each(read),
            }
        }
    }

    /// Free every event before sequence number `upto`, for a reader that read them through an
    /// [`Observer`] of its own and says when it is done. Only forward.
    pub fn release_to(&self, upto: u64) {
        let _one_at_a_time = self.consumers.lock();
        // SAFETY: the lock is held for the whole life of the consumer.
        unsafe { self.ring.consumer() }.release(upto);
    }

    /// How many events a full ring refused under `drop-newest`.
    pub fn dropped(&self) -> u32 {
        self.observer().dropped()
    }
}

/// The time `clock` reads now as an event carries it: an NTP64 word, or `0` where the clock does
/// not know the date.
pub fn stamp_from(clock: &impl wz_session_core::epoch::EpochSource) -> u64 {
    clock.try_now_ntp64().map_or(0, |ntp| ntp.as_word())
}

/// The clock a process's C doors stamp their events with: the clocks the application registered
/// when `clock-source` is on, the system clock otherwise. The one place the doors' time is chosen,
/// so the log type needs no clock and a door and the stamp of `z_timestamp_new` read the same one.
pub fn process_clock() -> impl wz_session_core::epoch::EpochSource + Copy {
    #[cfg(feature = "clock-source")]
    {
        crate::instruments::epoch()
    }
    #[cfg(not(feature = "clock-source"))]
    {
        crate::timestamp_source::SystemEpoch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_clock::TimestampingEnabled;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_host_sync::model::{check, scope, switch_point};
    use wz_session_core::WhatAmI;

    /// The slots of the tests' logs: a count of the tests' own, so what they read of a full log
    /// does not move with the build's limit.
    const SLOTS: usize = 16;

    /// The slots of a log a test makes, leaked so the log outlives the test's threads.
    fn slots() -> &'static [Slot] {
        (0..SLOTS).map(|_| Slot::new()).collect::<Vec<_>>().leak()
    }

    fn log(policy: FullPolicy) -> EventLog<'static> {
        EventLog::new(slots(), policy).expect("the tests lend slots")
    }

    fn sequences(log: &EventLog<'_>) -> Vec<u64> {
        let mut out = Vec::new();
        let mut reader = log.observer().reader();
        loop {
            match reader.poll() {
                Read::Record(record) => out.push(record.sequence),
                Read::Lost { .. } => {}
                Read::Empty => return out,
            }
        }
    }

    #[test]
    fn the_policy_values_map_to_the_ring_policies() {
        assert_eq!(
            full_policy(EventRingFull::OverwriteOldest),
            FullPolicy::OverwriteOldest
        );
        assert_eq!(
            full_policy(EventRingFull::DropNewest),
            FullPolicy::DropNewest
        );
    }

    #[test]
    fn an_event_is_recorded_with_its_level_source_and_arguments() {
        let log = log(FullPolicy::OverwriteOldest);
        assert_eq!(log.emit_at(2, 0x1234, 99, &[7, 8]), Pushed::Stored(0));
        let mut reader = log.observer().reader();
        let Read::Record(record) = reader.poll() else {
            panic!("an event was recorded");
        };
        assert_eq!(
            (record.level, record.source, record.timestamp),
            (2, 0x1234, 99)
        );
        assert_eq!(&record.args[..2], &[7, 8]);
    }

    #[test]
    fn a_node_with_a_clock_stamps_the_event_and_one_without_records_time_zero() {
        let log = log(FullPolicy::OverwriteOldest);
        let router = NodeHlc::for_node_by(
            &[1],
            WhatAmI::Router,
            TimestampingEnabled::default(),
            &SessionPolicy::defaults(),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        let none = NodeHlc::disabled();
        log.emit(&router, 0, 1, &[]);
        log.emit(&none, 0, 2, &[]);
        let mut reader = log.observer().reader();
        let (Read::Record(first), Read::Record(second)) = (reader.poll(), reader.poll()) else {
            panic!("two events were recorded");
        };
        #[cfg(feature = "time-hlc")]
        assert!(first.timestamp > 0, "a router has a clock");
        let _ = first;
        assert_eq!(second.timestamp, 0, "a node with no clock records no time");
    }

    #[test]
    fn an_event_carries_the_time_of_the_clock_it_is_handed_and_zero_when_that_clock_cannot_say() {
        use wz_session_core::epoch::{EpochSource, EpochUnavailable, SinceEpoch};

        struct At(Option<u64>);
        impl EpochSource for At {
            fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
                self.0
                    .map(|secs| SinceEpoch { secs, nanos: 0 })
                    .ok_or(EpochUnavailable)
            }
        }

        // Two logs in one process carry two clocks' times: the log names no global clock.
        let first = log(FullPolicy::OverwriteOldest);
        let second = log(FullPolicy::OverwriteOldest);
        first.emit_from(&At(Some(1_000)), 1, 5, &[3]);
        second.emit_from(&At(Some(2_000)), 1, 5, &[3]);
        second.emit_from(&At(None), 1, 6, &[]);
        let stamped = |log: &EventLog<'_>, index: usize| {
            let mut reader = log.observer().reader();
            let mut found = None;
            for _ in 0..=index {
                found = Some(reader.poll());
            }
            match found {
                Some(Read::Record(record)) => record.timestamp,
                other => panic!("event {index} was recorded: {other:?}"),
            }
        };
        assert_eq!(stamped(&first, 0) >> 32, 1_000);
        assert_eq!(stamped(&second, 0) >> 32, 2_000);
        assert_eq!(
            stamped(&second, 1),
            0,
            "a clock that cannot say records time 0"
        );
    }

    #[test]
    fn the_process_clock_is_a_real_time() {
        use wz_session_core::epoch::EpochSource;
        let log = log(FullPolicy::OverwriteOldest);
        log.emit_from(&process_clock(), 1, 5, &[3]);
        let Read::Record(record) = log.observer().reader().poll() else {
            panic!("an event was recorded");
        };
        assert!(
            record.timestamp >> 32 > 1_700_000_000,
            "{}",
            record.timestamp >> 32
        );
        let _ = process_clock().try_now_ntp64();
    }

    #[test]
    fn under_overwrite_oldest_the_log_keeps_the_latest_and_loses_nothing_it_can_count() {
        let log = log(FullPolicy::OverwriteOldest);
        let total = SLOTS as u64 + 10;
        for _ in 0..total {
            log.emit_at(0, 0, 0, &[]);
        }
        let seen = sequences(&log);
        assert_eq!(seen.len(), SLOTS);
        assert_eq!(seen.last().copied(), Some(total - 1));
        assert_eq!(log.dropped(), 0, "overwriting refuses nothing");
    }

    #[test]
    fn under_drop_newest_the_log_keeps_the_beginning_counts_and_a_drain_makes_room() {
        let log = log(FullPolicy::DropNewest);
        let total = SLOTS as u64 + 5;
        for _ in 0..total {
            log.emit_at(0, 0, 0, &[]);
        }
        assert_eq!(log.dropped(), 5);
        assert_eq!(
            sequences(&log).first().copied(),
            Some(0),
            "the beginning is kept"
        );

        let mut drained = 0;
        log.drain(|read| {
            assert!(matches!(read, Read::Record(_)));
            drained += 1;
        });
        assert_eq!(drained, SLOTS);
        assert_eq!(
            log.emit_at(0, 0, 0, &[]),
            Pushed::Stored(SLOTS as u64),
            "a drained log has room"
        );
    }

    /// What a caller of `act` finds of a log of `before` events, full at `SLOTS`, while another
    /// holds the lock `held` gives: nothing done, under every schedule of the two, and the act done
    /// once the lock is let go. In some schedule the actor came to the lock while it was held, or
    /// the search proves nothing.
    fn waits_for_the_one_at_a_time(
        before: usize,
        held: impl for<'a> Fn(&'a EventLog<'static>) -> &'a Mutex<()> + Send + Sync + 'static,
        act: impl Fn(&EventLog<'static>) + Send + Sync + 'static,
        done: impl Fn(&EventLog<'static>) -> bool + Send + Sync + 'static,
    ) {
        let met = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&met);
        check(move || {
            let log = log(FullPolicy::DropNewest);
            for _ in 0..before {
                log.emit_at(0, 0, 0, &[]);
            }
            let asked = AtomicBool::new(false);
            let one = held(&log).lock();
            scope(|scope| {
                scope.spawn(|| {
                    asked.store(true, Ordering::Relaxed);
                    act(&log);
                });
                switch_point();
                assert!(!done(&log), "the ring had two at once");
                counted.fetch_add(
                    usize::from(asked.load(Ordering::Relaxed)),
                    Ordering::Relaxed,
                );
                drop(one);
            });
            assert!(done(&log));
        });
        assert!(
            met.load(Ordering::Relaxed) > 0,
            "CONTROL: no schedule reached the lock while it was held"
        );
    }

    /// An event waits for the one being written, so the ring has one producer at a time, which is
    /// what the ring asks of its owner. Turned red by an emit that takes no lock.
    #[test]
    fn an_event_waits_for_the_one_being_written() {
        waits_for_the_one_at_a_time(
            1,
            |log| &log.producers,
            |log| {
                log.emit_at(0, 1, 0, &[]);
            },
            |log| log.observer().stored() == 2,
        );
    }

    /// A drain and a release wait for the consumer that is in the ring, which has one at a time.
    /// Turned red by either taking no lock.
    #[test]
    fn a_drain_and_a_release_wait_for_the_consumer_that_is_in() {
        fn has_room(log: &EventLog<'static>) -> bool {
            matches!(log.emit_at(0, 0, 0, &[]), Pushed::Stored(_))
        }
        waits_for_the_one_at_a_time(
            SLOTS,
            |log| &log.consumers,
            |log| log.drain(|_| {}),
            has_room,
        );
        waits_for_the_one_at_a_time(
            SLOTS,
            |log| &log.consumers,
            |log| log.release_to(1),
            has_room,
        );
    }

    /// A log built from a snapshot gives up what that snapshot's `event-ring-full` says, whatever
    /// the build states: each value the build's domain holds is selected, handed in, and the ring
    /// filled one past its slots.
    #[test]
    fn a_log_gives_up_what_the_snapshot_it_is_handed_says() {
        let mut built = 0;
        for value in [EventRingFull::OverwriteOldest, EventRingFull::DropNewest] {
            let mut policy = SessionPolicy::defaults();
            if policy.select_event_ring_full(value).is_err() {
                // The build's domain leaves this value out: no creator can hand it.
                continue;
            }
            let log = EventLog::of_policy(slots(), &policy).expect("the test lends slots");
            for _ in 0..=SLOTS {
                log.emit_at(0, 0, 0, &[]);
            }
            assert_eq!(
                log.dropped(),
                u32::from(value == EventRingFull::DropNewest),
                "{}",
                value.id()
            );
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }

    /// A log lent no slot is refused by the ring's name for it, and one lent slots holds as many
    /// records as it was lent. Turned red by a log that keeps a size of its own.
    #[test]
    fn a_log_holds_the_slots_it_is_lent_and_none_is_refused() {
        assert!(matches!(
            EventLog::new(&[], FullPolicy::OverwriteOldest),
            Err(RingRefused::NoSlot)
        ));
        assert_eq!(log(FullPolicy::OverwriteOldest).capacity(), SLOTS);
    }
}
