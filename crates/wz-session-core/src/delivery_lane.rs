// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bookkeeping of a bounded lane between the receive path and the task that runs a
//! subscriber's callbacks.
//!
//! # What it is
//!
//! The receive path copies a sample into a byte area and goes on; a separate consumer runs the
//! callbacks later, in order. What the lane has to decide is how much may wait, and what happens
//! at the bound. It holds the counts and the places, nothing else: the BYTES are the host's. A
//! host with a heap keeps a `Vec`, one with none keeps a static array, and the lane tells it where
//! in that area a sample goes ([`crate::delivery_lane::Reservation::offset`]) and how long it is.
//! The lane reads no clock, allocates nothing, starts no task and does no I/O, so every host uses
//! the one set of rules.
//!
//! # Three bounds at once
//!
//! A sample is admitted only when all three hold: an event slot is free under the event quota, its
//! bytes fit the byte area, and the callbacks it will make fit the callback budget. The first two
//! are charged when the sample is reserved and the third when it is published, because how many
//! callbacks a sample owes is known only after the host has looked up who subscribes to its key.
//!
//! # Where the bounds come from
//!
//! `EVENTS`, the const parameter, sizes the event slots, which only the build can size. A host
//! builds the lane of an entity with [`crate::delivery_lane::DeliveryLane::with_limits`], from the
//! limits of the session that declares it: `DELIVERY_LANE_EVENTS` is how many of those slots the
//! lane admits, `DELIVERY_LANE_BYTES` the size of its byte area and `DELIVERY_LANE_CALLBACKS` its
//! callback budget.
//!
//! # The rules it states once
//!
//! * Samples leave in the order they were reserved. A sample that was reserved but not yet
//!   published holds the head of the lane: [`crate::delivery_lane::DeliveryLane::front`] says
//!   [`crate::delivery_lane::Next::Waiting`] and passes nothing behind it.
//! * A refusal at either step returns every charge it took, and a refused sample takes no callback
//!   budget. A refusal after the reservation leaves the slot to be skipped in order; its bytes and
//!   event slot come back when the head reaches it.
//! * A sample that owes more callbacks than the whole budget is admitted only when it is the only
//!   sample in the lane, so a large fan-out is delayed and never starved.
//! * The byte area is a ring. A sample's bytes are contiguous: one that does not fit before the end
//!   of the area is placed at the start, and the tail it skipped is charged to it. The bound counts
//!   the charge, not the length.
//! * Every refusal is counted by reason, saturating. A counter that wrapped would hide the
//!   overload it exists to show.
//! * A lane that is stopping admits nothing; it is stopped when every sample it admitted has been
//!   delivered or skipped.

use crate::limit_binding::Quota;
use crate::limits::SessionLimits;
use crate::reliability::Reliability;

// The lane with the bytes of what waits in it, for a host with a heap: the one copy-in every
// engine's offloaded subscription runs, under the host's own lock and wake.
#[cfg(feature = "alloc")]
pub mod copied;

/// Why the lane did not admit a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Every event slot is taken.
    EventsFull,
    /// The sample's bytes do not fit the byte area, wrap charge included.
    BytesFull,
    /// The callbacks the sample owes do not fit the callback budget.
    CallbacksFull,
    /// The lane is stopping.
    Stopping,
    /// The host has no consumer to run the callbacks. The lane never decides this; the host says
    /// it through [`crate::delivery_lane::DeliveryLane::refuse_no_consumer`] so that it is counted
    /// beside the others.
    NoConsumer,
}

/// What the receive path answers for a sample the lane refused, by how the sample was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overload {
    /// The sample is dropped without a result: it was sent best-effort, and the sender asked for no
    /// more.
    Drop,
    /// The receive path reports a resource-limit result, recorded as a LOCAL delivery failure and
    /// not as the peer's fault: the sample was sent reliably, so losing it silently would break
    /// what the sender was promised.
    LocalResourceLimit,
}

impl Overload {
    /// The answer for a sample sent with `reliability`. One function, so no host chooses it.
    pub const fn of(reliability: Reliability) -> Self {
        match reliability {
            Reliability::BestEffort => Overload::Drop,
            Reliability::Reliable => Overload::LocalResourceLimit,
        }
    }
}

/// A place in the lane that a producer holds between [`DeliveryLane::reserve`] and
/// [`DeliveryLane::publish`] or [`DeliveryLane::cancel`]. It is not `Clone`: the producer gives it
/// back exactly once, and the type says so.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a reservation holds the head of the lane until it is published or cancelled"]
pub struct Reservation {
    index: usize,
    offset: usize,
    bytes: usize,
}

impl Reservation {
    /// Where in the host's byte area the sample's `bytes` go.
    pub const fn offset(&self) -> usize {
        self.offset
    }

    /// How many bytes were reserved at [`Self::offset`].
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The event slot the sample holds, below the lane's `EVENTS`: a host that keeps a record
    /// beside each sample (its kind, its timestamp) keeps it at this index, and the consumer finds
    /// it at [`Delivery::index`].
    pub const fn index(&self) -> usize {
        self.index
    }
}

/// A published sample at the head of the lane, as the consumer reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delivery {
    /// The event slot it holds: [`Reservation::index`] of the reservation it was admitted by.
    pub index: usize,
    /// Where its bytes are in the host's byte area.
    pub offset: usize,
    /// How many bytes it holds.
    pub bytes: usize,
    /// How many callbacks it owes.
    pub callbacks: usize,
}

/// What the head of the lane is, as [`DeliveryLane::front`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Nothing waits.
    Empty,
    /// The head was reserved and is not published yet: the consumer waits for it and passes
    /// nothing behind it.
    Waiting,
    /// A published sample is at the head. It stays there, holding its charges, until the consumer
    /// calls [`DeliveryLane::complete`].
    Ready(Delivery),
    /// The lane's slots disagree with its counts: a slot inside it is free, or a reservation named a
    /// slot it did not hold reserved. Nothing in it can be handed out in order, so it admits
    /// nothing more ([`DeliveryLane::is_broken`]) and the host ends what feeds it.
    Broken,
}

/// How many samples the lane refused, by reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Refused {
    /// Every reason together.
    pub total: usize,
    /// [`Refusal::EventsFull`].
    pub events_full: usize,
    /// [`Refusal::BytesFull`].
    pub bytes_full: usize,
    /// [`Refusal::CallbacksFull`].
    pub callbacks_full: usize,
    /// [`Refusal::Stopping`].
    pub stopping: usize,
    /// [`Refusal::NoConsumer`].
    pub no_consumer: usize,
}

/// A snapshot of the lane: what waits, against what bound, and what was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Event slots in use, reserved ones included.
    pub queued_events: usize,
    /// The most samples the lane admits at once: its event slots, or fewer where its event quota
    /// states fewer.
    pub event_capacity: usize,
    /// Of those, the ones reserved and not yet published.
    pub reserved_events: usize,
    /// Callbacks owed by the published samples.
    pub pending_callbacks: usize,
    /// The callback budget.
    pub callback_budget: usize,
    /// Bytes charged, wrap padding included.
    pub pending_bytes: usize,
    /// The byte area's size.
    pub byte_capacity: usize,
    /// Refusals by reason.
    pub refused: Refused,
    /// Samples admitted and then taken out again to make room for a newer one
    /// ([`DeliveryLane::evict_latest`]). Not a refusal: each was admitted, and each was lost.
    pub evicted: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Free,
    /// Reserved; the producer has not published or cancelled it.
    Reserved,
    /// Published with callbacks owed.
    Ready,
    /// Refused after the reservation, cancelled, or owing nothing: the consumer skips it.
    Void,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    offset: usize,
    bytes: usize,
    /// What the byte area is charged for this entry: its length, and the padding at the end of the
    /// area it skipped to stay contiguous.
    charge: usize,
    callbacks: usize,
    phase: Phase,
}

impl Entry {
    const FREE: Entry = Entry {
        offset: 0,
        bytes: 0,
        charge: 0,
        callbacks: 0,
        phase: Phase::Free,
    };
}

/// `at` moved on by `n` in a ring of `cap`, which `at` is inside of.
const fn advance(at: usize, n: usize, cap: usize) -> usize {
    // `at` is inside the ring and `n` at most `cap`, so `room` is exact and neither branch
    // wraps.
    let room = cap.wrapping_sub(at);
    if n >= room {
        n.wrapping_sub(room)
    } else {
        at.wrapping_add(n)
    }
}

/// The lane. `EVENTS` is how many samples it holds at most.
#[derive(Debug, Clone)]
pub struct DeliveryLane<const EVENTS: usize> {
    entries: [Entry; EVENTS],
    head: usize,
    len: usize,
    /// The most samples the lane admits at once, never more than `EVENTS`.
    event_quota: Quota,
    byte_capacity: usize,
    byte_head: usize,
    byte_tail: usize,
    byte_used: usize,
    callback_budget: usize,
    pending_callbacks: usize,
    reserved: usize,
    stopping: bool,
    broken: bool,
    refused: Refused,
    evicted: usize,
}

impl<const EVENTS: usize> DeliveryLane<EVENTS> {
    /// The event slots the lane is built with. A host that keeps a record beside each sample sizes
    /// its records by this: every [`Reservation::index`] is below it.
    pub const SLOTS: usize = EVENTS;

    /// A lane over a byte area of `byte_capacity` bytes that admits callbacks up to
    /// `callback_budget` at once, and a sample into each of its `EVENTS` slots. A bound of zero is
    /// a lane nothing can enter, so it is refused where it is built.
    pub const fn new(byte_capacity: usize, callback_budget: usize) -> Self {
        assert!(EVENTS > 0, "a lane with no event slot admits nothing");
        assert!(byte_capacity > 0, "a lane with no byte area admits nothing");
        assert!(
            callback_budget > 0,
            "a lane with no callback budget admits nothing"
        );
        Self::bounded(Quota::at_most(EVENTS), byte_capacity, callback_budget)
    }

    /// The lane of an entity declared on a session whose limits are `limits`: it admits
    /// `DELIVERY_LANE_EVENTS` samples, no more than its `EVENTS` slots, over a byte area of
    /// `DELIVERY_LANE_BYTES` bytes, with a callback budget of `DELIVERY_LANE_CALLBACKS`. A quota
    /// of `0` admits nothing, and a callback budget of no bound admits every callback.
    pub const fn with_limits(limits: &SessionLimits) -> Self {
        Self::with_bounds(limits, limits.delivery_lane_bytes(), None, None)
    }

    /// The lane [`Self::with_limits`] makes, over a byte area of `byte_capacity` bytes rather than
    /// `DELIVERY_LANE_BYTES`, and admitting `events` samples and `callbacks` callbacks where its
    /// maker states them, in place of `DELIVERY_LANE_EVENTS` and `DELIVERY_LANE_CALLBACKS`: the
    /// lane of what its maker states the bounds of itself. `events` is never more than the
    /// `EVENTS` slots.
    pub const fn with_bounds(
        limits: &SessionLimits,
        byte_capacity: usize,
        events: Option<usize>,
        callbacks: Option<usize>,
    ) -> Self {
        assert!(EVENTS > 0, "a lane with no event slot admits nothing");
        assert!(byte_capacity > 0, "a lane with no byte area admits nothing");
        let callback_budget = match callbacks {
            Some(stated) => stated,
            None => match limits.delivery_lane_callbacks().most() {
                Some(most) => most,
                None => usize::MAX,
            },
        };
        let event_quota = match events {
            Some(stated) => Quota::at_most(stated),
            None => limits.delivery_lane_events(),
        };
        Self::bounded(event_quota, byte_capacity, callback_budget)
    }

    const fn bounded(event_quota: Quota, byte_capacity: usize, callback_budget: usize) -> Self {
        Self {
            entries: [Entry::FREE; EVENTS],
            head: 0,
            len: 0,
            event_quota: event_quota.tighter(Quota::at_most(EVENTS)),
            byte_capacity,
            byte_head: 0,
            byte_tail: 0,
            byte_used: 0,
            callback_budget,
            pending_callbacks: 0,
            reserved: 0,
            stopping: false,
            broken: false,
            refused: Refused {
                total: 0,
                events_full: 0,
                bytes_full: 0,
                callbacks_full: 0,
                stopping: 0,
                no_consumer: 0,
            },
            evicted: 0,
        }
    }

    fn count(&mut self, why: Refusal) -> Refusal {
        let by_reason = match why {
            Refusal::EventsFull => &mut self.refused.events_full,
            Refusal::BytesFull => &mut self.refused.bytes_full,
            Refusal::CallbacksFull => &mut self.refused.callbacks_full,
            Refusal::Stopping => &mut self.refused.stopping,
            Refusal::NoConsumer => &mut self.refused.no_consumer,
        };
        *by_reason = by_reason.saturating_add(1);
        self.refused.total = self.refused.total.saturating_add(1);
        why
    }

    /// The slots disagree with the counts: the lane admits nothing more and answers broken at its
    /// head, in every build, rather than hand out what it can no longer order.
    #[cold]
    fn break_down(&mut self) -> Refusal {
        self.broken = true;
        self.stopping = true;
        self.count(Refusal::Stopping)
    }

    /// Whether the lane found its slots disagreeing with its counts ([`Next::Broken`]).
    pub const fn is_broken(&self) -> bool {
        self.broken
    }

    /// The host has no consumer for a sample: count it beside the lane's own refusals and return
    /// it, so the host answers it as it answers any other.
    pub fn refuse_no_consumer(&mut self) -> Refusal {
        self.count(Refusal::NoConsumer)
    }

    /// Where a sample of `n` bytes goes, and what the byte area is charged for it; `None` when it
    /// does not fit. A sample is never split: if it does not fit before the end of the area, it
    /// goes to the start, and the end it skipped is part of the charge.
    fn place(&self, n: usize) -> Option<(usize, usize)> {
        let (head, tail, cap) = (self.byte_head, self.byte_tail, self.byte_capacity);
        // The charges never pass the area, and both ends are inside it: each difference below is
        // exact.
        let free = cap.wrapping_sub(self.byte_used);
        if n == 0 {
            return Some((tail, 0));
        }
        if tail >= head {
            let pad = cap.wrapping_sub(tail);
            if n <= pad && n <= free {
                return Some((tail, n));
            }
            if n <= head && pad <= free && n <= free.wrapping_sub(pad) {
                return Some((0, pad.wrapping_add(n)));
            }
        } else if n <= head.wrapping_sub(tail) && n <= free {
            return Some((tail, n));
        }
        None
    }

    /// Whether a sample of `bytes` bytes would be admitted by [`Self::reserve`] now, and the
    /// reason when it would not, WITHOUT counting a refusal. A host that waits for room instead of
    /// refusing asks this, because asking [`Self::reserve`] would count an overload that is only a
    /// wait. A sample that is longer than the whole byte area never fits, however empty the lane.
    pub fn fits(&self, bytes: usize) -> Result<(), Refusal> {
        if self.stopping {
            Err(Refusal::Stopping)
        } else if !self.event_quota.admits(self.len.wrapping_add(1)) {
            Err(Refusal::EventsFull)
        } else if self.place(bytes).is_none() {
            Err(Refusal::BytesFull)
        } else {
            Ok(())
        }
    }

    /// Whether a sample of `bytes` bytes could be admitted by an empty lane: it is not longer than
    /// the byte area. A host that waits for room refuses a sample for which this is `false`,
    /// because waiting for it would never end.
    pub const fn can_ever_fit(&self, bytes: usize) -> bool {
        bytes <= self.byte_capacity
    }

    /// Take a slot and room for `bytes` bytes, or say why not. The producer writes the sample at
    /// [`Reservation::offset`] and then calls [`Self::publish`], or [`Self::cancel`] if it cannot.
    /// Until it does, the reservation holds the head of the lane.
    pub fn reserve(&mut self, bytes: usize) -> Result<Reservation, Refusal> {
        if self.stopping {
            return Err(self.count(Refusal::Stopping));
        }
        if !self.event_quota.admits(self.len.wrapping_add(1)) {
            return Err(self.count(Refusal::EventsFull));
        }
        let Some((offset, charge)) = self.place(bytes) else {
            return Err(self.count(Refusal::BytesFull));
        };
        // The quota is at most `EVENTS`, so the slot after the last one is in the ring, and free.
        let index = advance(self.head, self.len, EVENTS);
        let Some(slot) = self
            .entries
            .get_mut(index)
            .filter(|slot| slot.phase == Phase::Free)
        else {
            return Err(self.break_down());
        };
        *slot = Entry {
            offset,
            bytes,
            charge,
            callbacks: 0,
            phase: Phase::Reserved,
        };
        self.byte_tail = advance(offset, bytes, self.byte_capacity);
        self.byte_used = self.byte_used.wrapping_add(charge);
        self.len = self.len.wrapping_add(1);
        self.reserved = self.reserved.wrapping_add(1);
        Ok(Reservation {
            index,
            offset,
            bytes,
        })
    }

    /// The producer wrote the sample and it owes `callbacks` callbacks. Charges them against the
    /// budget, or says why not and leaves the slot to be skipped.
    ///
    /// A sample that owes none is not a refusal: nobody subscribes to its key, so it is skipped
    /// quietly. A sample that owes more than the whole budget is admitted only when it is the only
    /// one in the lane. A budget of `0`, which only a stated quota gives, admits no callback.
    pub fn publish(&mut self, reservation: Reservation, callbacks: usize) -> Result<(), Refusal> {
        let at = reservation.index;
        if !self.holds_reserved(at) {
            return Err(self.break_down());
        }
        self.reserved = self.reserved.wrapping_sub(1);
        let outcome = if self.stopping {
            Err(Refusal::Stopping)
        } else if callbacks != 0 && !self.admits_callbacks(callbacks) {
            Err(Refusal::CallbacksFull)
        } else {
            Ok(())
        };
        // A reservation names a slot of this lane, which `reserve` found in the ring.
        if let Some(entry) = self.entries.get_mut(at) {
            if outcome.is_ok() && callbacks != 0 {
                self.pending_callbacks = self.pending_callbacks.wrapping_add(callbacks);
                entry.callbacks = callbacks;
                entry.phase = Phase::Ready;
            } else {
                entry.phase = Phase::Void;
            }
        }
        outcome.map_err(|why| self.count(why))
    }

    /// Whether [`Self::publish`] would charge a sample `callbacks` callbacks now, WITHOUT counting
    /// a refusal: what a producer that finds a sample's callbacks one at a time asks before it adds
    /// each, so that the sample it publishes is not refused for them. The samples reserved and not
    /// yet published, the producer's own among them, count as the lane's.
    pub const fn admits_callbacks(&self, callbacks: usize) -> bool {
        let budget = self.callback_budget;
        let pending = self.pending_callbacks;
        if budget > 0 && callbacks > budget {
            self.len == 1
        } else {
            pending <= budget && callbacks <= budget.wrapping_sub(pending)
        }
    }

    /// Lengthen `reservation` by `bytes` bytes right after the ones it holds, or answer `false`
    /// and change nothing: what a producer asks whose sample grows as it is written (a list it adds
    /// to as it finds each item). Only the newest reservation grows, and only into room that
    /// follows it in the area: a sample is never split, so bytes that would go past the end of the
    /// area, or onto the oldest sample's, are not taken.
    pub fn extend(&mut self, reservation: &mut Reservation, bytes: usize) -> bool {
        let at = reservation.index;
        let newest = self
            .len
            .checked_sub(1)
            .is_some_and(|last| at == advance(self.head, last, EVENTS));
        let Some(entry) = self.entries.get_mut(at) else {
            return false;
        };
        if !newest || entry.phase != Phase::Reserved {
            return false;
        }
        let cap = self.byte_capacity;
        // A reservation lies inside the area, so its end is at most `cap`: the sums and the
        // differences below are exact.
        let end = reservation.offset.wrapping_add(reservation.bytes);
        // The newest sample's bytes end where the free room starts; it runs to the oldest
        // sample's bytes when those lie after it, and to the end of the area when they do not.
        let after = if self.byte_head > end {
            self.byte_head.wrapping_sub(end)
        } else {
            cap.wrapping_sub(end)
        };
        if bytes > after || bytes > cap.wrapping_sub(self.byte_used) {
            return false;
        }
        entry.bytes = entry.bytes.wrapping_add(bytes);
        entry.charge = entry.charge.wrapping_add(bytes);
        self.byte_tail = advance(entry.offset, entry.bytes, cap);
        self.byte_used = self.byte_used.wrapping_add(bytes);
        reservation.bytes = reservation.bytes.wrapping_add(bytes);
        true
    }

    /// The producer could not write the sample after all (its own failure, not the lane's): the
    /// slot is skipped in order and nothing is counted as a refusal.
    pub fn cancel(&mut self, reservation: Reservation) {
        if !self.holds_reserved(reservation.index) {
            let _ = self.break_down();
            return;
        }
        self.reserved = self.reserved.wrapping_sub(1);
        if let Some(entry) = self.entries.get_mut(reservation.index) {
            entry.phase = Phase::Void;
        }
    }

    /// Whether the slot `at` is one a producer holds reserved.
    fn holds_reserved(&self, at: usize) -> bool {
        self.entries
            .get(at)
            .is_some_and(|entry| entry.phase == Phase::Reserved)
    }

    /// Take the newest admitted sample out of the lane and give its charges back at once, so that
    /// a newer one can be admitted in its place: what `keep-latest` does where `block` waits and
    /// `reject` refuses. Answers the event slot it held, so the host can drop the record it keeps
    /// beside the sample and count it; `None` when there is nothing it may take.
    ///
    /// It takes from the NEWEST end, never the oldest, for two reasons the ring forces. The head is
    /// the sample the consumer may be running its callbacks for ([`Self::front`] does not say
    /// whether it has begun), so it is never touched. And bytes come back to a ring from its
    /// tail: a sample taken from the middle would keep its charge until the head reached it,
    /// and free no room now, which is the only thing this is for. So the lane keeps what it has
    /// begun delivering and the older samples queued behind it, and the newest of them is what
    /// is lost; the sample that follows is then admitted, so the newest sample is always the
    /// last one in the lane.
    ///
    /// A slot that is reserved and not yet published is not taken: its producer holds it. Nothing
    /// is counted as a refusal; [`Stats::evicted`] counts it.
    pub fn evict_latest(&mut self) -> Option<usize> {
        let last = self.len.checked_sub(1).filter(|&last| last != 0)?;
        let at = advance(self.head, last, EVENTS);
        let slot = self.entries.get_mut(at)?;
        if slot.phase == Phase::Reserved {
            return None;
        }
        let entry = core::mem::replace(slot, Entry::FREE);
        // Where the byte area ended before this sample was placed: a sample that wrapped skipped
        // `pad` bytes at the end of the area, and the tail was there. A charge holds the bytes
        // and the padding, and the lane's sums hold the charge, so no difference here wraps.
        let pad = entry.charge.wrapping_sub(entry.bytes);
        self.byte_tail = if pad > 0 {
            self.byte_capacity.wrapping_sub(pad)
        } else {
            entry.offset
        };
        self.byte_used = self.byte_used.wrapping_sub(entry.charge);
        self.pending_callbacks = self.pending_callbacks.wrapping_sub(entry.callbacks);
        self.len = last;
        self.evicted = self.evicted.saturating_add(1);
        Some(at)
    }

    /// Give the head's charges back and move on.
    fn pop(&mut self) {
        // The head is a slot of the ring, which `advance` keeps it.
        let Some(slot) = self.entries.get_mut(self.head) else {
            return;
        };
        let entry = core::mem::replace(slot, Entry::FREE);
        self.pending_callbacks = self.pending_callbacks.wrapping_sub(entry.callbacks);
        self.byte_head = advance(self.byte_head, entry.charge, self.byte_capacity);
        self.byte_used = self.byte_used.wrapping_sub(entry.charge);
        self.head = advance(self.head, 1, EVENTS);
        self.len = self.len.wrapping_sub(1);
        if self.len == 0 {
            // Nothing is charged, so the area starts over: a sample is not split by where the
            // last one happened to end.
            self.byte_head = 0;
            self.byte_tail = 0;
            self.byte_used = 0;
        }
    }

    /// What the head of the lane is. Skipped slots at the head are passed over here. The answer
    /// does not change until the consumer calls [`Self::complete`], the producer publishes the head,
    /// or a skipped slot is passed.
    pub fn front(&mut self) -> Next {
        if self.broken {
            return Next::Broken;
        }
        loop {
            if self.len == 0 {
                return Next::Empty;
            }
            let Some(&entry) = self.entries.get(self.head) else {
                let _ = self.break_down();
                return Next::Broken;
            };
            match entry.phase {
                Phase::Void => self.pop(),
                Phase::Reserved => return Next::Waiting,
                Phase::Ready => {
                    return Next::Ready(Delivery {
                        index: self.head,
                        offset: entry.offset,
                        bytes: entry.bytes,
                        callbacks: entry.callbacks,
                    })
                }
                Phase::Free => {
                    let _ = self.break_down();
                    return Next::Broken;
                }
            }
        }
    }

    /// The consumer has run the callbacks of the head sample: its charges come back. Returns
    /// whether there was a published sample at the head to complete.
    pub fn complete(&mut self) -> bool {
        let head = self.entries.get(self.head).map(|entry| entry.phase);
        if self.len == 0 || head != Some(Phase::Ready) {
            return false;
        }
        self.pop();
        true
    }

    /// Admit nothing more. What was admitted is still delivered or skipped.
    pub fn stop(&mut self) {
        self.stopping = true;
    }

    /// Whether the lane is stopping or stopped.
    pub const fn is_stopping(&self) -> bool {
        self.stopping
    }

    /// Whether the lane is stopped: it was told to stop and everything it admitted is delivered or
    /// skipped, so a host may take the byte area back.
    pub const fn is_stopped(&self) -> bool {
        self.stopping && self.len == 0
    }

    /// A snapshot of the lane.
    pub const fn stats(&self) -> Stats {
        Stats {
            queued_events: self.len,
            event_capacity: match self.event_quota.most() {
                Some(most) => most,
                None => EVENTS,
            },
            reserved_events: self.reserved,
            pending_callbacks: self.pending_callbacks,
            callback_budget: self.callback_budget,
            pending_bytes: self.byte_used,
            byte_capacity: self.byte_capacity,
            refused: self.refused,
            evicted: self.evicted,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane<const E: usize>(bytes: usize, callbacks: usize) -> DeliveryLane<E> {
        DeliveryLane::new(bytes, callbacks)
    }

    /// Reserve and publish one sample, and say what it took.
    fn admit<const E: usize>(
        lane: &mut DeliveryLane<E>,
        bytes: usize,
        callbacks: usize,
    ) -> Result<Delivery, Refusal> {
        let r = lane.reserve(bytes)?;
        let (index, offset, len) = (r.index(), r.offset(), r.bytes());
        lane.publish(r, callbacks)?;
        Ok(Delivery {
            index,
            offset,
            bytes: len,
            callbacks,
        })
    }

    #[test]
    fn a_full_lane_refuses_by_events_and_takes_the_slot_back_when_one_completes() {
        let mut lane = lane::<2>(100, 10);
        admit(&mut lane, 1, 1).unwrap();
        admit(&mut lane, 1, 1).unwrap();
        assert_eq!(lane.reserve(1).unwrap_err(), Refusal::EventsFull);
        assert_eq!(lane.stats().refused.events_full, 1);
        assert!(matches!(lane.front(), Next::Ready(_)));
        assert!(lane.complete());
        admit(&mut lane, 1, 1).expect("the slot came back");
    }

    #[test]
    fn a_sample_that_does_not_fit_the_byte_area_is_refused_and_takes_nothing() {
        let mut lane = lane::<4>(10, 10);
        admit(&mut lane, 8, 1).unwrap();
        assert_eq!(lane.reserve(3).unwrap_err(), Refusal::BytesFull);
        assert_eq!(lane.stats().refused.bytes_full, 1);
        assert_eq!(
            lane.stats().queued_events,
            1,
            "a refused reserve took no slot"
        );
        assert_eq!(lane.stats().pending_bytes, 8);
        assert_eq!(
            lane.reserve(11).unwrap_err(),
            Refusal::BytesFull,
            "longer than the area"
        );
    }

    #[test]
    fn a_sample_is_not_split_across_the_end_of_the_area_and_the_skipped_tail_is_charged() {
        let mut lane = lane::<4>(10, 10);
        let first = admit(&mut lane, 6, 1).unwrap();
        let second = admit(&mut lane, 3, 1).unwrap();
        assert_eq!((first.offset, second.offset), (0, 6));
        // The first sample is delivered; its six bytes are free at the start of the area.
        assert!(matches!(lane.front(), Next::Ready(d) if d.offset == 0));
        assert!(lane.complete());
        // Five bytes do not fit in the one byte left at the end (offset 9): they go to the start.
        let wrapped = admit(&mut lane, 5, 1).unwrap();
        assert_eq!(wrapped.offset, 0, "placed at the start, whole");
        assert_eq!(
            lane.stats().pending_bytes,
            3 + (1 + 5),
            "the byte left at the end is charged to the sample that skipped it"
        );
    }

    #[test]
    fn an_empty_lane_starts_its_area_over() {
        let mut lane = lane::<4>(10, 10);
        admit(&mut lane, 7, 1).unwrap();
        assert!(matches!(lane.front(), Next::Ready(_)));
        assert!(lane.complete());
        let again = admit(&mut lane, 9, 1).unwrap();
        assert_eq!(again.offset, 0, "nothing is charged, so nothing is skipped");
        assert_eq!(lane.stats().pending_bytes, 9);
    }

    #[test]
    fn a_sample_with_no_bytes_takes_a_slot_and_no_room() {
        let mut lane = lane::<2>(4, 10);
        admit(&mut lane, 4, 1).unwrap();
        let empty = admit(&mut lane, 0, 1).expect("an empty payload needs no room");
        assert_eq!(empty.bytes, 0);
        assert_eq!(lane.stats().pending_bytes, 4);
    }

    /// A reserved sample grows into the room after it and is published whole, and the next sample
    /// is placed after what it grew to.
    #[test]
    fn a_reserved_sample_grows_into_the_room_after_it() {
        let mut lane = lane::<4>(10, 10);
        let mut grown = lane.reserve(4).unwrap();
        assert!(lane.extend(&mut grown, 3));
        assert_eq!((grown.offset(), grown.bytes()), (0, 7));
        assert_eq!(lane.stats().pending_bytes, 7);
        lane.publish(grown, 1).unwrap();
        assert!(matches!(lane.front(), Next::Ready(d) if d.bytes == 7));
        let next = admit(&mut lane, 3, 1).unwrap();
        assert_eq!(next.offset, 7, "placed after what the first grew to");
        assert_eq!(lane.stats().refused.total, 0, "growing refuses nothing");
    }

    /// A sample does not grow past the end of the area, nor onto the oldest sample's bytes; what
    /// is refused leaves the lane as it was.
    #[test]
    fn a_sample_does_not_grow_past_the_end_or_onto_the_oldest() {
        let mut lane = lane::<4>(10, 10);
        admit(&mut lane, 4, 1).unwrap();
        admit(&mut lane, 4, 1).unwrap();
        assert!(lane.complete(), "the first four bytes are free");
        let mut at_the_end = lane.reserve(2).unwrap();
        assert_eq!(at_the_end.offset(), 8);
        assert!(!lane.extend(&mut at_the_end, 1), "past the end of the area");
        assert_eq!(at_the_end.bytes(), 2);
        lane.publish(at_the_end, 1).unwrap();
        let mut wrapped = lane.reserve(2).unwrap();
        assert_eq!(wrapped.offset(), 0);
        assert!(lane.extend(&mut wrapped, 2), "the room before the oldest");
        assert!(
            !lane.extend(&mut wrapped, 1),
            "onto the oldest sample's bytes"
        );
        assert_eq!(wrapped.bytes(), 4);
        assert_eq!(lane.stats().pending_bytes, 4 + 2 + 4);
        lane.publish(wrapped, 1).unwrap();
    }

    /// Only the newest reservation grows: one behind it would run onto its bytes.
    #[test]
    fn only_the_newest_reservation_grows() {
        let mut lane = lane::<4>(10, 10);
        let mut older = lane.reserve(2).unwrap();
        let mut newer = lane.reserve(2).unwrap();
        assert!(!lane.extend(&mut older, 1));
        assert!(lane.extend(&mut newer, 1));
        assert_eq!((older.bytes(), newer.bytes()), (2, 3));
        lane.cancel(older);
        lane.cancel(newer);
    }

    /// Asking whether callbacks fit counts no refusal, and answers as `publish` does.
    #[test]
    fn asking_whether_callbacks_fit_counts_nothing() {
        let mut lane = lane::<4>(100, 4);
        admit(&mut lane, 1, 3).unwrap();
        assert!(lane.admits_callbacks(1));
        assert!(!lane.admits_callbacks(2));
        assert_eq!(lane.stats().refused.total, 0);
        assert_eq!(admit(&mut lane, 1, 2).unwrap_err(), Refusal::CallbacksFull);
    }

    #[test]
    fn callbacks_past_the_budget_are_refused_and_the_refused_sample_takes_none() {
        let mut lane = lane::<4>(100, 4);
        admit(&mut lane, 1, 3).unwrap();
        assert_eq!(admit(&mut lane, 1, 2).unwrap_err(), Refusal::CallbacksFull);
        let stats = lane.stats();
        assert_eq!(
            stats.pending_callbacks, 3,
            "the refused sample took no callback budget"
        );
        assert_eq!(stats.refused.callbacks_full, 1);
        assert_eq!(
            stats.queued_events, 2,
            "its slot waits to be skipped in order"
        );
        // The refused slot is skipped, in order, behind the first.
        assert!(matches!(lane.front(), Next::Ready(d) if d.callbacks == 3));
        assert!(lane.complete());
        assert_eq!(
            lane.front(),
            Next::Empty,
            "the refused slot was passed over"
        );
        assert_eq!(lane.stats().pending_bytes, 0, "and its bytes came back");
    }

    #[test]
    fn a_sample_that_owes_more_than_the_budget_is_admitted_only_alone() {
        let mut lane = lane::<4>(100, 2);
        admit(&mut lane, 1, 5).expect("alone, it is admitted");
        assert_eq!(
            lane.stats().pending_callbacks,
            5,
            "the budget is overdrawn by the one sample that needs it"
        );
        assert_eq!(
            admit(&mut lane, 1, 1).unwrap_err(),
            Refusal::CallbacksFull,
            "nothing more is admitted while the budget is overdrawn"
        );
        assert!(lane.complete());
        assert_eq!(lane.front(), Next::Empty);

        admit(&mut lane, 1, 1).unwrap();
        assert_eq!(
            admit(&mut lane, 1, 5).unwrap_err(),
            Refusal::CallbacksFull,
            "not alone, it is refused"
        );
    }

    #[test]
    fn a_sample_that_owes_no_callback_is_skipped_and_is_not_a_refusal() {
        let mut lane = lane::<2>(10, 10);
        admit(&mut lane, 4, 0).expect("nobody subscribes: not refused");
        assert_eq!(lane.stats().refused.total, 0);
        assert_eq!(lane.front(), Next::Empty);
        assert_eq!(lane.stats().pending_bytes, 0);
    }

    #[test]
    fn a_reserved_head_holds_everything_behind_it() {
        let mut lane = lane::<4>(100, 10);
        let head = lane.reserve(2).unwrap();
        let _ = admit(&mut lane, 2, 1).unwrap();
        assert_eq!(lane.front(), Next::Waiting, "the head is not published");
        assert!(
            !lane.complete(),
            "nothing to complete behind a reserved head"
        );
        lane.publish(head, 1).unwrap();
        assert!(matches!(lane.front(), Next::Ready(_)));
        assert!(lane.complete());
        assert!(
            matches!(lane.front(), Next::Ready(_)),
            "then the one behind it"
        );
    }

    #[test]
    fn a_cancelled_reservation_is_skipped_in_order_and_is_not_a_refusal() {
        let mut lane = lane::<4>(100, 10);
        let first = lane.reserve(3).unwrap();
        admit(&mut lane, 2, 1).unwrap();
        lane.cancel(first);
        assert_eq!(lane.stats().refused.total, 0);
        assert!(matches!(lane.front(), Next::Ready(d) if d.bytes == 2));
        assert!(lane.complete());
        assert_eq!(lane.stats().pending_bytes, 0);
        assert_eq!(lane.stats().queued_events, 0);
    }

    #[test]
    fn samples_leave_in_the_order_they_were_reserved() {
        let mut lane = lane::<4>(100, 10);
        for callbacks in 1..=3 {
            admit(&mut lane, 1, callbacks).unwrap();
        }
        let mut seen = [0usize; 3];
        for slot in &mut seen {
            let Next::Ready(delivery) = lane.front() else {
                panic!("a sample is ready")
            };
            *slot = delivery.callbacks;
            assert!(lane.complete());
        }
        assert_eq!(seen, [1, 2, 3]);
    }

    #[test]
    fn a_stopping_lane_admits_nothing_and_is_stopped_when_what_it_admitted_is_gone() {
        let mut lane = lane::<4>(100, 10);
        admit(&mut lane, 1, 1).unwrap();
        let held = lane.reserve(1).unwrap();
        lane.stop();
        assert!(lane.is_stopping());
        assert_eq!(lane.reserve(1).unwrap_err(), Refusal::Stopping);
        assert_eq!(lane.stats().refused.stopping, 1);
        assert!(!lane.is_stopped(), "a sample is still waiting");
        assert!(matches!(lane.front(), Next::Ready(_)));
        assert!(lane.complete());
        assert!(!lane.is_stopped(), "a reservation is still held");
        assert_eq!(
            lane.publish(held, 1).unwrap_err(),
            Refusal::Stopping,
            "a sample published after the stop is not delivered"
        );
        assert_eq!(lane.front(), Next::Empty);
        assert!(lane.is_stopped());
    }

    #[test]
    fn fits_says_what_reserve_would_say_and_counts_nothing() {
        let mut lane = lane::<2>(10, 10);
        assert_eq!(lane.fits(4), Ok(()));
        admit(&mut lane, 8, 1).unwrap();
        assert_eq!(lane.fits(3), Err(Refusal::BytesFull));
        admit(&mut lane, 0, 1).unwrap();
        assert_eq!(lane.fits(0), Err(Refusal::EventsFull));
        lane.stop();
        assert_eq!(lane.fits(0), Err(Refusal::Stopping));
        assert_eq!(
            lane.stats().refused.total,
            0,
            "asking whether a sample fits is not a refusal"
        );
    }

    #[test]
    fn a_sample_longer_than_the_area_can_never_fit_and_one_that_fits_empty_can() {
        let lane = lane::<2>(10, 10);
        assert!(lane.can_ever_fit(10));
        assert!(!lane.can_ever_fit(11));
    }

    #[test]
    fn the_host_counts_a_missing_consumer_beside_the_lanes_own_refusals() {
        let mut lane = lane::<1>(10, 10);
        assert_eq!(lane.refuse_no_consumer(), Refusal::NoConsumer);
        let refused = lane.stats().refused;
        assert_eq!((refused.no_consumer, refused.total), (1, 1));
    }

    #[test]
    fn a_counter_saturates_and_does_not_wrap() {
        let mut lane = lane::<1>(10, 10);
        lane.refused.events_full = usize::MAX;
        lane.refused.total = usize::MAX;
        admit(&mut lane, 1, 1).unwrap();
        assert_eq!(lane.reserve(1).unwrap_err(), Refusal::EventsFull);
        assert_eq!(lane.stats().refused.events_full, usize::MAX);
        assert_eq!(lane.stats().refused.total, usize::MAX);
    }

    #[test]
    fn a_refusal_is_answered_by_how_the_sample_was_sent() {
        assert_eq!(Overload::of(Reliability::BestEffort), Overload::Drop);
        assert_eq!(
            Overload::of(Reliability::Reliable),
            Overload::LocalResourceLimit
        );
    }

    /// An empty lane, and a lane of one, have nothing to take: the one sample is the head, which
    /// the consumer may be running its callbacks for.
    #[test]
    fn evict_latest_never_takes_the_head() {
        let mut lane = lane::<3>(16, 4);
        assert_eq!(lane.evict_latest(), None);
        admit(&mut lane, 4, 1).unwrap();
        assert_eq!(lane.evict_latest(), None);
        assert_eq!(lane.stats().evicted, 0);
        assert!(matches!(lane.front(), Next::Ready(_)));
    }

    /// With every event slot taken, taking the newest sample makes room for the next at once, the
    /// head and the older sample stay in their order, and the newest ends up last.
    #[test]
    fn evict_latest_makes_room_in_the_event_slots_and_keeps_the_older_samples() {
        let mut lane = lane::<3>(64, 8);
        let first = admit(&mut lane, 4, 1).unwrap();
        let second = admit(&mut lane, 4, 1).unwrap();
        let third = admit(&mut lane, 4, 1).unwrap();
        assert_eq!(lane.fits(4), Err(Refusal::EventsFull));

        assert_eq!(lane.evict_latest(), Some(third.index));
        assert_eq!(lane.fits(4), Ok(()));
        let fourth = admit(&mut lane, 4, 1).unwrap();

        let mut seen = std::vec::Vec::new();
        while let Next::Ready(delivery) = lane.front() {
            seen.push(delivery.offset);
            assert!(lane.complete());
        }
        assert_eq!(seen, [first.offset, second.offset, fourth.offset]);
        assert_eq!(lane.stats().evicted, 1);
        assert_eq!(
            lane.stats().refused.total,
            0,
            "a sample taken out is not a refusal"
        );
    }

    /// The byte area is a ring that gives bytes back at its tail: taking a sample that wrapped
    /// returns its padding too, and the sample that follows is placed where it would have been.
    #[test]
    fn evict_latest_gives_back_the_bytes_of_a_sample_that_wrapped() {
        let mut lane = lane::<4>(10, 8);
        admit(&mut lane, 4, 1).unwrap();
        admit(&mut lane, 4, 1).unwrap();
        assert!(matches!(lane.front(), Next::Ready(_)));
        assert!(lane.complete());
        // Four bytes do not fit before the end of the area (two are left), so the sample goes
        // to the start and is charged the two bytes it skipped.
        let wrapped = admit(&mut lane, 4, 1).unwrap();
        assert_eq!(wrapped.offset, 0);
        assert_eq!(lane.stats().pending_bytes, 4 + 6);

        assert_eq!(lane.evict_latest(), Some(wrapped.index));
        assert_eq!(lane.stats().pending_bytes, 4);
        let again = admit(&mut lane, 4, 1).unwrap();
        assert_eq!(again.offset, 0, "placed as the sample taken out was");
        assert_eq!(lane.stats().pending_bytes, 4 + 6);
    }

    /// A sample taken out gives its callbacks back to the budget, so the budget does not fill with
    /// samples that will never be delivered.
    #[test]
    fn evict_latest_gives_back_the_callbacks_the_sample_owed() {
        let mut lane = lane::<3>(64, 4);
        admit(&mut lane, 4, 1).unwrap();
        admit(&mut lane, 4, 3).unwrap();
        assert_eq!(lane.stats().pending_callbacks, 4);
        assert!(lane.evict_latest().is_some());
        assert_eq!(lane.stats().pending_callbacks, 1);
    }

    /// A slot a producer has reserved and not published is the producer's: the newest sample that
    /// can be taken is not behind it.
    #[test]
    fn evict_latest_leaves_a_reserved_slot_alone() {
        let mut lane = lane::<3>(64, 4);
        admit(&mut lane, 4, 1).unwrap();
        admit(&mut lane, 4, 1).unwrap();
        let reservation = lane.reserve(4).unwrap();
        assert_eq!(lane.evict_latest(), None);
        lane.cancel(reservation);
        assert!(lane.evict_latest().is_some(), "a skipped slot can be taken");
    }

    /// The lane against a model, over many interleavings of the producer's and the consumer's
    /// steps: whatever the order, the bytes of two live samples never overlap, the charges add up
    /// to what the counters say, and the samples that are delivered are the published ones, in the
    /// order they were reserved.
    #[test]
    fn whatever_the_interleaving_the_lane_keeps_its_bytes_apart_and_its_order() {
        use std::collections::VecDeque;
        use std::vec::Vec;

        const EVENTS: usize = 5;
        const BYTES: usize = 24;
        const BUDGET: usize = 6;

        for seed in 1u32..=400 {
            let mut state = seed.wrapping_mul(2_246_822_519).max(1);
            let mut rng = move || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state
            };
            let mut lane = DeliveryLane::<EVENTS>::new(BYTES, BUDGET);
            let mut area = [0u8; BYTES];
            // Reservations the producer holds, with the id written into their bytes.
            let mut held: Vec<(Reservation, u8)> = Vec::new();
            // Ids of the samples admitted into the lane, in reservation order, with whether each
            // will be delivered (published with callbacks, not refused).
            let mut order: VecDeque<(u8, Option<usize>)> = VecDeque::new();
            let mut next_id = 1u8;
            let mut stopped_asked = false;

            for _ in 0..200 {
                match rng() % 7 {
                    0 | 1 => {
                        let bytes = (rng() % 9) as usize;
                        if let Ok(r) = lane.reserve(bytes) {
                            let id = next_id;
                            next_id = next_id.wrapping_add(1).max(1);
                            area[r.offset()..r.offset() + r.bytes()].fill(id);
                            order.push_back((id, None));
                            held.push((r, id));
                        }
                    }
                    2 | 3 if !held.is_empty() => {
                        let at = (rng() as usize) % held.len();
                        let (r, id) = held.remove(at);
                        let callbacks = (rng() % (BUDGET as u32 + 3)) as usize;
                        let slot = order.iter_mut().find(|(i, _)| *i == id).unwrap();
                        match lane.publish(r, callbacks) {
                            Ok(()) if callbacks > 0 => slot.1 = Some(callbacks),
                            _ => {}
                        }
                    }
                    4 if !held.is_empty() && rng() % 4 == 0 => {
                        let at = (rng() as usize) % held.len();
                        let (r, _) = held.remove(at);
                        lane.cancel(r);
                    }
                    5 => {
                        // The consumer takes whatever is ready.
                        while let Next::Ready(delivery) = lane.front() {
                            // The head of the model is the oldest admitted sample that is not
                            // skipped, and it is the one delivered.
                            let (id, owed) = loop {
                                let front = order.pop_front().expect("the model has it");
                                if front.1.is_some() {
                                    break front;
                                }
                                assert!(
                                    !held.iter().any(|(_, held_id)| *held_id == front.0),
                                    "a skipped sample is passed only once published or cancelled"
                                );
                            };
                            assert_eq!(Some(delivery.callbacks), owed);
                            assert!(
                                area[delivery.offset..delivery.offset + delivery.bytes]
                                    .iter()
                                    .all(|byte| *byte == id),
                                "seed {seed}: another sample was written over this one"
                            );
                            assert!(lane.complete());
                        }
                    }
                    // The newest sample is taken out: it is the last the model admitted, and it
                    // is not one a producer still holds.
                    6 if lane.evict_latest().is_some() => {
                        let newest = order.pop_back().expect("the model has it");
                        assert!(
                            !held.iter().any(|(_, held_id)| *held_id == newest.0),
                            "seed {seed}: a reserved sample was taken"
                        );
                    }
                    _ => {}
                }
                if !stopped_asked && rng() % 97 == 0 {
                    lane.stop();
                    stopped_asked = true;
                }
                check(&lane, seed);
            }
        }
    }

    /// What must hold whatever was done to the lane.
    fn check<const E: usize>(lane: &DeliveryLane<E>, seed: u32) {
        let mut charged = 0usize;
        let mut callbacks = 0usize;
        let mut reserved = 0usize;
        let mut live: std::vec::Vec<(usize, usize)> = std::vec::Vec::new();
        for place in 0..lane.len {
            let entry = lane.entries[advance(lane.head, place, E)];
            assert_ne!(
                entry.phase,
                Phase::Free,
                "seed {seed}: a free slot inside the lane"
            );
            charged += entry.charge;
            if entry.phase == Phase::Ready {
                callbacks += entry.callbacks;
            }
            if entry.phase == Phase::Reserved {
                reserved += 1;
            }
            if entry.bytes != 0 {
                assert!(
                    entry.offset + entry.bytes <= lane.byte_capacity,
                    "seed {seed}: a sample runs past the end of the area"
                );
                live.push((entry.offset, entry.offset + entry.bytes));
            }
        }
        assert_eq!(charged, lane.byte_used, "seed {seed}: the charges add up");
        assert!(lane.byte_used <= lane.byte_capacity, "seed {seed}");
        assert_eq!(callbacks, lane.pending_callbacks, "seed {seed}");
        assert_eq!(reserved, lane.reserved, "seed {seed}");
        live.sort_unstable();
        for pair in live.windows(2) {
            assert!(
                pair[0].1 <= pair[1].0,
                "seed {seed}: two live samples overlap"
            );
        }
    }

    /// A free slot inside the lane, or a reservation of a slot the lane does not hold reserved, is a
    /// lane whose slots disagree with its counts: its head answers broken, not empty, and it admits
    /// nothing more, in every build. Turned red by a check that only a debug build makes, or by a
    /// broken head answered as an empty lane.
    #[test]
    fn a_slot_that_disagrees_with_the_counts_breaks_the_lane() {
        let mut freed = lane::<4>(64, 8);
        admit(&mut freed, 4, 1).expect("room");
        let head = freed.head;
        freed.entries[head].phase = Phase::Free;
        assert_eq!(freed.front(), Next::Broken);
        assert!(freed.is_broken());
        assert_eq!(
            freed.stats().queued_events,
            1,
            "CONTROL: the count still holds it"
        );
        assert_eq!(freed.reserve(4), Err(Refusal::Stopping));
        assert_eq!(freed.front(), Next::Broken, "it stays broken");

        let mut stale = lane::<4>(64, 8);
        let unreserved = Reservation {
            index: 1,
            offset: 0,
            bytes: 0,
        };
        assert_eq!(stale.publish(unreserved, 1), Err(Refusal::Stopping));
        assert!(stale.is_broken());
        assert_eq!(stale.front(), Next::Broken);
        assert_eq!(stale.stats().reserved_events, 0, "no count moved for it");
    }
}
