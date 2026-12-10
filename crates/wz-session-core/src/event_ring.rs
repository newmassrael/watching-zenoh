// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A ring of fixed-size event records with one producer and any number of readers (the event
//! records of the observation plane).
//!
//! # What it is
//!
//! A node that has something to say about itself (a link came up, a session closed, a sample was
//! dropped) says it as a record: a sequence number, a level, a source, a time and a few integers.
//! Text is not stored. The format a record is read with is a constant the reader holds, so a record
//! costs a few words and nothing is formatted on the node.
//!
//! The ring holds the last records, as many as the slots its owner lends it ([`EventRing::new`]):
//! the owner sizes them when it opens, from its limit, and the ring keeps no storage of its own.
//! It reads no clock, allocates nothing, starts no task and takes no lock, so every host uses the
//! one set of rules, and its slots can lie in a region a reset leaves alone.
//!
//! # One producer, many readers
//!
//! [`EventRing::split`] takes `&mut self` and hands out three parts: the [`Producer`], which is the
//! only writer and is neither `Clone` nor `Copy`; the [`Consumer`], the only reader that frees what
//! it has passed; and the [`Observer`], which is `Copy` and makes any number of non-consuming
//! [`Reader`]s. The single-producer rule is the borrow checker's, so the write side needs no
//! atomic read-modify-write and a Cortex-M0, which has none, runs it. The write side never waits
//! for a reader, and a reader never makes the producer wait: there is nothing for either to wait
//! on.
//!
//! # The protocol (a per-slot sequence lock)
//!
//! Every slot has a generation word `gen` beside its record, and the record is stored as plain
//! 32-bit atomic words, so a reader that sees half a record sees an atomic value of each word and
//! not a data race. For the record with sequence number `n`, in slot `n` modulo the slots, on lap
//! `n` over the slots (the producer, and a reader going from one record to the next, step to the
//! next slot and wrap by a comparison; only a reader that starts at a number it was handed
//! divides):
//!
//! * the producer stores `gen = 2 * lap + 1` (odd: being written), then the record words, then
//!   `gen = 2 * lap + 2` (even: complete), and last the ring's `next` word, `n + 1`;
//! * a reader of `n` loads `gen`; if it is `2 * lap + 2` it copies the words and loads `gen` again,
//!   and the copy is the record only if `gen` has not moved.
//!
//! A `gen` behind the one the reader wants means the producer has not got there. A `gen` ahead of
//! it means the slot has been written again, so the record was overwritten: the reader reports the
//! gap, skips to the oldest record still alive and goes on.
//!
//! # Loss is a gap in the sequence
//!
//! Sequence numbers are consecutive per ring. A reader that sees `n` and then `n + 3` knows exactly
//! three records are gone, so overwritten records need no separate count, and each reader counts
//! only its own losses. A node that wants the number without the walk reads [`Observer::dropped`],
//! which counts what the `drop-newest` policy refused.
//!
//! Sequence numbers are per ring. The records of several rings are put in order by their time
//! stamp, which is a hybrid logical clock's and so never goes back on one node.
//!
//! # What a full ring does
//!
//! [`FullPolicy::OverwriteOldest`] writes over the oldest record. It keeps the latest, which is what
//! a post-mortem wants, and it needs no reader at all. [`FullPolicy::DropNewest`] refuses the new
//! record and counts it. It keeps the beginning, which is what a boot trace wants, and so it needs
//! the [`Consumer`] to say how far it has read.
//!
//! # Windows
//!
//! The words a reader compares are 32 bits wide and compared modulo 2^32, as TCP compares its own.
//! A reader must therefore read at least once in every `2^31` records, and in every `slots * 2^30`
//! records; a reader that sleeps past that cannot tell that it slept. At a record a microsecond that
//! is more than half an hour for the first bound, and the second is larger for any ring of a
//! hundred slots.

use core::sync::atomic::{fence, AtomicU32, Ordering};

/// What a full ring does with the record it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullPolicy {
    /// Write over the oldest record. The ring keeps the latest, as many as it has slots.
    OverwriteOldest,
    /// Refuse the new record and count it. The ring keeps what it has until the [`Consumer`] frees
    /// it.
    DropNewest,
}

/// One event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record<const ARGS: usize> {
    /// The record's number in its ring: the first is 0, and each is one more than the last.
    pub sequence: u64,
    /// How serious it is, in the producer's own scale.
    pub level: u8,
    /// What said it, in the producer's own numbering.
    pub source: u16,
    /// When, as the hybrid logical clock stamped it (`0` where there was no clock).
    pub timestamp: u64,
    /// How many of [`Self::args`] are meaningful.
    pub arg_count: u8,
    /// The integers the format is filled with.
    pub args: [u64; ARGS],
}

/// What [`Producer::push`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pushed {
    /// The record is in the ring, as the sequence number given.
    Stored(u64),
    /// The ring was full under [`FullPolicy::DropNewest`] and the record was refused.
    Dropped,
}

/// What a read found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read<const ARGS: usize> {
    /// The next record.
    Record(Record<ARGS>),
    /// Nothing newer than what was read.
    Empty,
    /// `missed` records were overwritten before they were read, and the reader has moved to the
    /// oldest one still alive. The next read continues from there.
    Lost {
        /// How many records are gone. At least 1.
        missed: u64,
    },
}

/// One slot of a ring: a record's words and the generation word that guards them. A ring's slots
/// are a run of these its owner lends it ([`EventRing::new`]); a slot of all zero bytes is an
/// empty one, as [`Self::new`] makes.
pub struct Slot<const ARGS: usize> {
    gen: AtomicU32,
    seq_lo: AtomicU32,
    seq_hi: AtomicU32,
    /// `level | arg_count << 8 | source << 16`.
    meta: AtomicU32,
    ts_lo: AtomicU32,
    ts_hi: AtomicU32,
    args_lo: [AtomicU32; ARGS],
    args_hi: [AtomicU32; ARGS],
}

impl<const ARGS: usize> Slot<ARGS> {
    /// An empty slot.
    pub const fn new() -> Self {
        Self {
            gen: AtomicU32::new(0),
            seq_lo: AtomicU32::new(0),
            seq_hi: AtomicU32::new(0),
            meta: AtomicU32::new(0),
            ts_lo: AtomicU32::new(0),
            ts_hi: AtomicU32::new(0),
            args_lo: [const { AtomicU32::new(0) }; ARGS],
            args_hi: [const { AtomicU32::new(0) }; ARGS],
        }
    }
}

impl<const ARGS: usize> Default for Slot<ARGS> {
    fn default() -> Self {
        Self::new()
    }
}

/// The ring: the slots its owner lent it, each record with up to `ARGS` integer arguments.
pub struct EventRing<'s, const ARGS: usize> {
    slots: &'s [Slot<ARGS>],
    /// The sequence number of the next record to be written, as two words. Written only by the
    /// producer; the low word is what a reader polls, the pair is what a new reader starts from.
    next_lo: AtomicU32,
    next_hi: AtomicU32,
    /// Where the next record is written: its slot and its lap. Written only by the producer,
    /// before it publishes `next`, so a producer made after it starts there without dividing.
    next_slot: AtomicU32,
    next_lap: AtomicU32,
    /// The sequence number of the oldest record the [`Consumer`] has not freed, as two words.
    /// Written only by the consumer; read by the producer under [`FullPolicy::DropNewest`].
    tail_lo: AtomicU32,
    tail_hi: AtomicU32,
    /// Records refused under [`FullPolicy::DropNewest`]. Written only by the producer.
    dropped: AtomicU32,
    policy: FullPolicy,
}

/// Where a sequence number lies in a ring: its slot, and its lap, as the word a `gen` is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    slot: usize,
    lap: u32,
}

impl Place {
    /// The place of the sequence number after this one in a ring of `slots` slots: the next slot,
    /// or the first of the next lap past the last.
    fn step(self, slots: usize) -> Self {
        let slot = self.slot.saturating_add(1);
        if slot < slots {
            Self {
                slot,
                lap: self.lap,
            }
        } else {
            Self {
                slot: 0,
                lap: self.lap.wrapping_add(1),
            }
        }
    }

    /// The `gen` of a record at this place being written.
    const fn open(self) -> u32 {
        self.lap.wrapping_mul(2).wrapping_add(1)
    }

    /// The `gen` of a record at this place once written.
    const fn complete(self) -> u32 {
        self.lap.wrapping_mul(2).wrapping_add(2)
    }
}

/// The most slots a ring has: a `gen` is `2 * lap + 2` in 32 bits, compared modulo 2^32, so the
/// laps of a ring of `2^30` slots or more no longer tell one record from the one a lap before it.
pub const MAX_SLOTS: usize = (1 << 30) - 1;

/// The most arguments a record carries: their count is one byte of the record's meta word.
pub const MAX_ARGS: usize = 255;

/// Stops the compilation of a ring of records of `args` arguments unless it is at most
/// [`MAX_ARGS`]. [`EventRing::new`] evaluates it in a `const` block, so the argument count is
/// judged for each ring a program names, when the program is compiled.
const fn assert_record_shape(args: usize) {
    assert!(
        args <= MAX_ARGS,
        "the argument count is one byte of the record's meta word"
    );
}

/// Whether `slots` slots can be a ring: one at least, and at most [`MAX_SLOTS`].
const fn judge_slots(slots: usize) -> Result<(), RingRefused> {
    if slots == 0 {
        Err(RingRefused::NoSlot)
    } else if slots > MAX_SLOTS {
        Err(RingRefused::PastMaxSlots)
    } else {
        Ok(())
    }
}

/// Why slots cannot be a ring ([`EventRing::new`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingRefused {
    /// No slot was lent: a ring with no slot holds nothing.
    NoSlot,
    /// More than [`MAX_SLOTS`] slots were lent: a ring this large cannot tell a lap from the lap
    /// before it.
    PastMaxSlots,
}

impl<'s, const ARGS: usize> EventRing<'s, ARGS> {
    /// An empty ring over `slots`, every one of which is empty. Refused, by name, when no slot is
    /// lent or more than [`MAX_SLOTS`]. A program that names a ring of records of more than
    /// [`MAX_ARGS`] arguments does not compile.
    pub const fn new(slots: &'s [Slot<ARGS>], policy: FullPolicy) -> Result<Self, RingRefused> {
        const { assert_record_shape(ARGS) };
        if let Err(refused) = judge_slots(slots.len()) {
            return Err(refused);
        }
        Ok(Self {
            slots,
            next_lo: AtomicU32::new(0),
            next_hi: AtomicU32::new(0),
            next_slot: AtomicU32::new(0),
            next_lap: AtomicU32::new(0),
            tail_lo: AtomicU32::new(0),
            tail_hi: AtomicU32::new(0),
            dropped: AtomicU32::new(0),
            policy,
        })
    }

    /// How many records the ring holds at most: the slots it was lent.
    pub const fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// The place of `sequence`: one division, for a reader that starts at a number it was handed
    /// or skips a gap. The ring has one slot or more, so both are defined.
    fn place_of(&self, sequence: u64) -> Place {
        let slots = self.slots.len() as u64;
        Place {
            slot: sequence.checked_rem(slots).unwrap_or(0) as usize,
            lap: sequence.checked_div(slots).unwrap_or(0) as u32,
        }
    }

    /// The slot at `place`.
    fn slot_at(&self, place: Place) -> Option<&Slot<ARGS>> {
        self.slots.get(place.slot)
    }

    /// What the ring does when it is full.
    pub const fn policy(&self) -> FullPolicy {
        self.policy
    }

    /// A handle that makes readers and counts, for a ring its owner shares, which cannot be split.
    /// Reading changes nothing, so no one can misuse it.
    pub const fn observer(&self) -> Observer<'_, ARGS> {
        Observer { ring: self }
    }

    /// The producer of a ring its owner shares, which `&mut self` cannot reach.
    ///
    /// # Safety
    ///
    /// At most one [`Producer`] of this ring may be alive at any time, and a new one must be made
    /// after the last was dropped, with whatever orders the two (a lock, a single thread). Two at
    /// once write the same slot, and a reader can then take half of one record and half of the
    /// other for a whole record.
    pub unsafe fn producer(&self) -> Producer<'_, ARGS> {
        Producer::of(self)
    }

    /// The consumer of a ring its owner shares.
    ///
    /// # Safety
    ///
    /// At most one [`Consumer`] of this ring may be alive at any time, ordered as for
    /// [`Self::producer`]. Two at once both free what they pass, and the producer may then write
    /// over a record the slower of them has not read.
    pub unsafe fn consumer(&self) -> Consumer<'_, ARGS> {
        Consumer {
            reader: Reader::at(self, pair(&self.tail_lo, &self.tail_hi)),
        }
    }

    /// The three parts of the ring. Taking `&mut self` is what makes the producer the only one:
    /// until all three are dropped the ring cannot be split again.
    pub fn split(&mut self) -> (Producer<'_, ARGS>, Consumer<'_, ARGS>, Observer<'_, ARGS>) {
        // Every field is an atomic, so the three parts share the ring; what makes the producer
        // the only one is the `&mut self` this reborrows from.
        let ring: &Self = self;
        let tail = pair(&ring.tail_lo, &ring.tail_hi);
        (
            Producer::of(ring),
            Consumer {
                reader: Reader::at(ring, tail),
            },
            Observer { ring },
        )
    }
}

/// A 64-bit value stored as two words, read when no one is changing it.
fn pair(lo: &AtomicU32, hi: &AtomicU32) -> u64 {
    loop {
        let high = hi.load(Ordering::Acquire);
        let low = lo.load(Ordering::Acquire);
        if hi.load(Ordering::Acquire) == high {
            return (u64::from(high) << 32) | u64::from(low);
        }
    }
}

fn store_pair(lo: &AtomicU32, hi: &AtomicU32, value: u64) {
    lo.store(value as u32, Ordering::Release);
    hi.store((value >> 32) as u32, Ordering::Release);
}

/// The only writer of a ring.
pub struct Producer<'a, const ARGS: usize> {
    ring: &'a EventRing<'a, ARGS>,
    /// The next sequence number: the producer's own, so it never reads what it wrote.
    head: u64,
    /// Where `head` is written.
    at: Place,
}

impl<'a, const ARGS: usize> Producer<'a, ARGS> {
    /// The producer of `ring`, which starts where the last one stopped: the place it published
    /// beside `next`, read after it, so no division is made.
    fn of(ring: &'a EventRing<'a, ARGS>) -> Self {
        let head = pair(&ring.next_lo, &ring.next_hi);
        let at = Place {
            slot: ring.next_slot.load(Ordering::Relaxed) as usize,
            lap: ring.next_lap.load(Ordering::Relaxed),
        };
        Self { ring, head, at }
    }

    /// Store a record. `args` beyond `ARGS` are ignored; fewer are stored as given and the rest
    /// read as zero.
    pub fn push(&mut self, level: u8, source: u16, timestamp: u64, args: &[u64]) -> Pushed {
        if self.ring.policy == FullPolicy::DropNewest {
            let tail = pair(&self.ring.tail_lo, &self.ring.tail_hi);
            // The tail is never past the head.
            if self.head.saturating_sub(tail) >= self.ring.slots.len() as u64 {
                let dropped = self.ring.dropped.load(Ordering::Relaxed);
                self.ring
                    .dropped
                    .store(dropped.saturating_add(1), Ordering::Relaxed);
                return Pushed::Dropped;
            }
        }
        let sequence = self.head;
        let args = args.get(..ARGS).unwrap_or(args);
        self.open();
        self.fill(level, source, timestamp, args);
        self.close();
        Pushed::Stored(sequence)
    }

    /// The first half of a write: the slot of `head` is marked as being written.
    fn open(&self) {
        if let Some(slot) = self.ring.slot_at(self.at) {
            slot.gen.store(self.at.open(), Ordering::Relaxed);
        }
        // The marker is ordered before every word of the record, so a reader that sees a word of
        // this record sees the marker (or a later one) when it looks again.
        fence(Ordering::Release);
    }

    /// The record's words, written as `head`.
    fn fill(&self, level: u8, source: u16, timestamp: u64, args: &[u64]) {
        let Some(slot) = self.ring.slot_at(self.at) else {
            return;
        };
        let sequence = self.head;
        slot.seq_lo.store(sequence as u32, Ordering::Relaxed);
        slot.seq_hi
            .store((sequence >> 32) as u32, Ordering::Relaxed);
        slot.meta.store(
            u32::from(level) | ((args.len() as u32) << 8) | (u32::from(source) << 16),
            Ordering::Relaxed,
        );
        slot.ts_lo.store(timestamp as u32, Ordering::Relaxed);
        slot.ts_hi
            .store((timestamp >> 32) as u32, Ordering::Relaxed);
        let values = args.iter().copied().chain(core::iter::repeat(0));
        for ((lo, hi), value) in slot.args_lo.iter().zip(&slot.args_hi).zip(values) {
            lo.store(value as u32, Ordering::Relaxed);
            hi.store((value >> 32) as u32, Ordering::Relaxed);
        }
    }

    /// The second half: the slot is complete, the producer moves to the next place, and the ring
    /// says it has one more.
    fn close(&mut self) {
        if let Some(slot) = self.ring.slot_at(self.at) {
            slot.gen.store(self.at.complete(), Ordering::Release);
        }
        self.head = self.head.saturating_add(1);
        self.at = self.at.step(self.ring.slots.len());
        // Before `next`, which a later producer reads first.
        self.ring
            .next_slot
            .store(self.at.slot as u32, Ordering::Relaxed);
        self.ring.next_lap.store(self.at.lap, Ordering::Relaxed);
        store_pair(&self.ring.next_lo, &self.ring.next_hi, self.head);
    }

    /// How many records have been stored.
    pub fn stored(&self) -> u64 {
        self.head
    }
}

/// Reads records without freeing any. Any number may exist at once.
pub struct Reader<'a, const ARGS: usize> {
    ring: &'a EventRing<'a, ARGS>,
    /// The sequence number this reader reads next, and where it lies; `None` until its first
    /// read, when it starts at the oldest record alive.
    cursor: Option<(u64, Place)>,
}

impl<'a, const ARGS: usize> Reader<'a, ARGS> {
    /// A reader of `ring` that reads `cursor` next.
    fn at(ring: &'a EventRing<'a, ARGS>, cursor: u64) -> Self {
        Self {
            ring,
            cursor: Some((cursor, ring.place_of(cursor))),
        }
    }

    /// The next record, or why there is none.
    pub fn poll(&mut self) -> Read<ARGS> {
        let ring = self.ring;
        let slots = ring.slots.len();
        let (cursor, at) = match self.cursor {
            Some(cursor) => cursor,
            None => {
                let next = pair(&ring.next_lo, &ring.next_hi);
                let oldest = next.saturating_sub(slots as u64);
                let start = (oldest, ring.place_of(oldest));
                self.cursor = Some(start);
                start
            }
        };
        let ahead = ring
            .next_lo
            .load(Ordering::Acquire)
            .wrapping_sub(cursor as u32) as i32;
        if ahead <= 0 {
            return Read::Empty;
        }
        let Some(slot) = ring.slot_at(at) else {
            return Read::Empty;
        };
        let before = slot.gen.load(Ordering::Acquire);
        let distance = before.wrapping_sub(at.complete()) as i32;
        if distance < 0 {
            // The producer published `next` after the slot was complete, so this is the slot of a
            // record not yet written: nothing to read.
            return Read::Empty;
        }
        if distance == 0 {
            let record = copy(slot);
            fence(Ordering::Acquire);
            let after = slot.gen.load(Ordering::Relaxed);
            if after == before && record.sequence == cursor {
                self.cursor = Some((cursor.saturating_add(1), at.step(slots)));
                return Read::Record(record);
            }
        }
        // The slot has been written again: the record is gone. Move to the oldest one alive, which
        // is at least the one after this.
        let next_lo = ring.next_lo.load(Ordering::Acquire);
        let ahead = next_lo.wrapping_sub(cursor as u32) as i32;
        let skip = i64::from(ahead).saturating_sub(slots as i64).max(1) as u64;
        let to = cursor.saturating_add(skip);
        self.cursor = Some((to, ring.place_of(to)));
        Read::Lost { missed: skip }
    }

    /// The sequence number this reader reads next, once it has read.
    pub fn cursor(&self) -> Option<u64> {
        self.cursor.map(|(cursor, _)| cursor)
    }
}

/// The words of a slot as a record. Not checked: the caller compares the slot's `gen` around it.
fn copy<const ARGS: usize>(slot: &Slot<ARGS>) -> Record<ARGS> {
    let meta = slot.meta.load(Ordering::Relaxed);
    let mut args = [0u64; ARGS];
    for (out, (lo, hi)) in args.iter_mut().zip(slot.args_lo.iter().zip(&slot.args_hi)) {
        *out = u64::from(hi.load(Ordering::Relaxed)) << 32 | u64::from(lo.load(Ordering::Relaxed));
    }
    Record {
        sequence: u64::from(slot.seq_hi.load(Ordering::Relaxed)) << 32
            | u64::from(slot.seq_lo.load(Ordering::Relaxed)),
        level: meta as u8,
        arg_count: (meta >> 8) as u8,
        source: (meta >> 16) as u16,
        timestamp: u64::from(slot.ts_hi.load(Ordering::Relaxed)) << 32
            | u64::from(slot.ts_lo.load(Ordering::Relaxed)),
        args,
    }
}

/// The only reader that frees what it has read. Under [`FullPolicy::OverwriteOldest`] it is an
/// ordinary reader; under [`FullPolicy::DropNewest`] what it passes is what the producer may
/// overwrite.
pub struct Consumer<'a, const ARGS: usize> {
    reader: Reader<'a, ARGS>,
}

impl<const ARGS: usize> Consumer<'_, ARGS> {
    /// The next record, or why there is none; a record read, or a gap skipped, is freed.
    pub fn poll(&mut self) -> Read<ARGS> {
        let read = self.reader.poll();
        if let Some(cursor) = self.reader.cursor() {
            store_pair(&self.reader.ring.tail_lo, &self.reader.ring.tail_hi, cursor);
        }
        read
    }

    /// Free everything before sequence number `upto`, for a caller that read the records through a
    /// reader of its own and says when it is done with them. Only forward, and never past what the
    /// producer has stored: a number past the end frees what there is.
    pub fn release(&mut self, upto: u64) {
        let ring = self.reader.ring;
        let stored = pair(&ring.next_lo, &ring.next_hi);
        let cursor = self.reader.cursor().unwrap_or(0);
        let to = upto.min(stored).max(cursor);
        self.reader.cursor = Some((to, ring.place_of(to)));
        store_pair(&ring.tail_lo, &ring.tail_hi, to);
    }
}

/// A handle that makes readers and counts. `Copy`: any number of threads hold one.
#[derive(Clone, Copy)]
pub struct Observer<'a, const ARGS: usize> {
    ring: &'a EventRing<'a, ARGS>,
}

impl<'a, const ARGS: usize> Observer<'a, ARGS> {
    /// A reader that starts at the oldest record alive and frees nothing.
    pub fn reader(&self) -> Reader<'a, ARGS> {
        Reader {
            ring: self.ring,
            cursor: None,
        }
    }

    /// A reader that starts at sequence number `cursor`, for a caller that keeps its own cursor
    /// between calls (a C program holds a number, not a Rust value). A cursor that names a record
    /// already overwritten is not an error: the first read reports the gap and moves on. A cursor
    /// ahead of the ring reads nothing until the producer gets there.
    pub fn reader_at(&self, cursor: u64) -> Reader<'a, ARGS> {
        Reader::at(self.ring, cursor)
    }

    /// How many records the producer refused under [`FullPolicy::DropNewest`]. Saturating: a
    /// counter that wrapped would hide the overload it exists to show.
    pub fn dropped(&self) -> u32 {
        self.ring.dropped.load(Ordering::Relaxed)
    }

    /// How many records have been stored, as of the last one the producer finished.
    pub fn stored(&self) -> u64 {
        pair(&self.ring.next_lo, &self.ring.next_hi)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// The slots of the tests' usual ring: four, of two arguments.
    fn four() -> [Slot<2>; 4] {
        [const { Slot::new() }; 4]
    }

    /// A ring over `slots`, which a test lends one or more of.
    fn ring_over<const A: usize>(slots: &[Slot<A>], policy: FullPolicy) -> EventRing<'_, A> {
        EventRing::new(slots, policy).expect("the test lends one slot or more")
    }

    fn read_all<const A: usize>(reader: &mut Reader<'_, A>) -> Vec<Read<A>> {
        let mut out = Vec::new();
        loop {
            match reader.poll() {
                Read::Empty => return out,
                other => out.push(other),
            }
        }
    }

    fn sequences<const A: usize>(reads: &[Read<A>]) -> Vec<i64> {
        reads
            .iter()
            .map(|read| match read {
                Read::Record(record) => record.sequence as i64,
                Read::Lost { missed } => -(*missed as i64),
                Read::Empty => unreachable!(),
            })
            .collect()
    }

    /// The ends of the shape of a ring: one slot to `MAX_SLOTS`, records of the most arguments
    /// and of the build's own count. A ring of one slot of no argument holds a record; one lent no
    /// slot is refused by name, as is a count of slots past the most. Turned red by a ring built
    /// over no slot, or by a bound one off at either end.
    #[test]
    fn a_ring_of_one_slot_to_the_most_is_built_and_one_of_no_slot_is_refused() {
        const { assert_record_shape(MAX_ARGS) };
        const { assert_record_shape(crate::caps::EVENT_RECORD_ARGS) };
        assert_eq!(judge_slots(1), Ok(()));
        assert_eq!(judge_slots(MAX_SLOTS), Ok(()));
        assert_eq!(judge_slots(0), Err(RingRefused::NoSlot));
        assert_eq!(judge_slots(MAX_SLOTS + 1), Err(RingRefused::PastMaxSlots));
        assert!(matches!(
            EventRing::<0>::new(&[], FullPolicy::OverwriteOldest),
            Err(RingRefused::NoSlot)
        ));
        let one = [const { Slot::<0>::new() }; 1];
        let mut ring = ring_over(&one, FullPolicy::OverwriteOldest);
        assert_eq!(ring.capacity(), 1);
        let (mut producer, _consumer, observer) = ring.split();
        assert_eq!(producer.push(1, 2, 3, &[]), Pushed::Stored(0));
        let mut reader = observer.reader();
        assert!(matches!(reader.poll(), Read::Record(record) if record.sequence == 0));
    }

    /// A record of more arguments than one byte counts.
    #[test]
    #[should_panic(expected = "one byte of the record's meta word")]
    fn a_record_of_more_arguments_than_a_byte_counts_is_refused() {
        assert_record_shape(core::hint::black_box(MAX_ARGS + 1));
    }

    /// Stepping from a place to the next, which wraps by a comparison, lands where dividing the
    /// sequence number puts it, over several laps of rings of one, three and four slots. Turned
    /// red by a step that wraps one slot early or late, or that moves no lap at the wrap.
    #[test]
    fn a_step_lands_where_the_division_puts_the_next_record() {
        let one = [const { Slot::<0>::new() }; 1];
        let three = [const { Slot::<0>::new() }; 3];
        let four = [const { Slot::<0>::new() }; 4];
        for slots in [&one[..], &three[..], &four[..]] {
            let ring = ring_over(slots, FullPolicy::OverwriteOldest);
            let mut at = ring.place_of(0);
            for sequence in 0..40u64 {
                assert_eq!(
                    at,
                    ring.place_of(sequence),
                    "{} slots, {sequence}",
                    slots.len()
                );
                at = at.step(slots.len());
            }
        }
    }

    #[test]
    fn a_record_is_read_back_as_it_was_stored() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        let (mut producer, _consumer, observer) = ring.split();
        assert_eq!(
            producer.push(3, 0xBEEF, 77, &[1, u64::MAX]),
            Pushed::Stored(0)
        );
        let mut reader = observer.reader();
        let Read::Record(record) = reader.poll() else {
            panic!("a record was stored");
        };
        assert_eq!(
            record,
            Record {
                sequence: 0,
                level: 3,
                source: 0xBEEF,
                timestamp: 77,
                arg_count: 2,
                args: [1, u64::MAX],
            }
        );
        assert_eq!(reader.poll(), Read::Empty);
    }

    #[test]
    fn fewer_arguments_than_the_ring_holds_read_as_zero_and_more_are_ignored() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        let (mut producer, _consumer, observer) = ring.split();
        producer.push(0, 0, 0, &[9]);
        producer.push(0, 0, 0, &[1, 2, 3, 4]);
        let reads = read_all(&mut observer.reader());
        let Read::Record(short) = reads[0] else {
            panic!()
        };
        let Read::Record(long) = reads[1] else {
            panic!()
        };
        assert_eq!((short.arg_count, short.args), (1, [9, 0]));
        assert_eq!((long.arg_count, long.args), (2, [1, 2]));
    }

    #[test]
    fn overwrite_oldest_keeps_the_latest_and_a_reader_that_fell_behind_is_told_how_many() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        let (mut producer, _consumer, observer) = ring.split();
        let mut early = observer.reader();
        producer.push(0, 0, 0, &[]);
        assert_eq!(sequences(&read_all(&mut early)), [0]);
        for _ in 0..10 {
            producer.push(0, 0, 0, &[]);
        }
        // 11 stored, 4 alive (7..=10); the reader has read 0 and so missed 1..=6.
        assert_eq!(sequences(&read_all(&mut early)), [-6, 7, 8, 9, 10]);
        // A reader that starts now starts at the oldest alive.
        assert_eq!(sequences(&read_all(&mut observer.reader())), [7, 8, 9, 10]);
    }

    #[test]
    fn drop_newest_keeps_the_beginning_counts_the_refusals_and_the_consumer_frees_room() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::DropNewest);
        let (mut producer, mut consumer, observer) = ring.split();
        for _ in 0..4 {
            assert!(matches!(producer.push(0, 0, 0, &[]), Pushed::Stored(_)));
        }
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Dropped);
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Dropped);
        assert_eq!(observer.dropped(), 2);

        let Read::Record(first) = consumer.poll() else {
            panic!()
        };
        assert_eq!(first.sequence, 0);
        assert_eq!(
            producer.push(0, 0, 0, &[]),
            Pushed::Stored(4),
            "one slot came back"
        );
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Dropped);

        let rest: Vec<i64> = std::iter::from_fn(|| match consumer.poll() {
            Read::Record(record) => Some(record.sequence as i64),
            _ => None,
        })
        .collect();
        assert_eq!(rest, [1, 2, 3, 4], "nothing the ring accepted was lost");
    }

    #[test]
    fn release_frees_up_to_a_number_only_forward_and_never_past_what_was_stored() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::DropNewest);
        let (mut producer, mut consumer, _observer) = ring.split();
        for _ in 0..4 {
            producer.push(0, 0, 0, &[]);
        }
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Dropped);
        consumer.release(2);
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Stored(4));
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Stored(5));
        assert_eq!(
            producer.push(0, 0, 0, &[]),
            Pushed::Dropped,
            "two were freed, two taken"
        );
        consumer.release(1);
        assert_eq!(
            producer.push(0, 0, 0, &[]),
            Pushed::Dropped,
            "a release only goes forward"
        );
        consumer.release(u64::MAX);
        assert_eq!(
            producer.push(0, 0, 0, &[]),
            Pushed::Stored(6),
            "a number past the end frees what there is, no more"
        );
    }

    #[test]
    fn readers_are_independent_and_none_of_them_frees_anything() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::DropNewest);
        let (mut producer, _consumer, observer) = ring.split();
        for _ in 0..4 {
            producer.push(0, 0, 0, &[]);
        }
        let mut one = observer.reader();
        let mut two = observer.reader();
        assert_eq!(sequences(&read_all(&mut one)), [0, 1, 2, 3]);
        assert_eq!(sequences(&read_all(&mut two)), [0, 1, 2, 3]);
        assert_eq!(
            producer.push(0, 0, 0, &[]),
            Pushed::Dropped,
            "readers do not consume; only the consumer frees"
        );
    }

    #[test]
    fn a_ring_in_a_static_is_written_one_producer_after_another_and_read_through_its_observer() {
        let slots = four();
        let ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        // One producer at a time, as a lock would order them.
        for round in 0..3u64 {
            // SAFETY: the previous producer is dropped at the end of the previous iteration.
            let mut producer = unsafe { ring.producer() };
            assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Stored(round));
        }
        assert_eq!(ring.observer().stored(), 3);
        assert_eq!(
            sequences(&read_all(&mut ring.observer().reader())),
            [0, 1, 2]
        );
    }

    #[test]
    fn a_reader_started_at_a_number_reads_from_there_and_is_told_of_a_gap_before_it() {
        let slots = four();
        let ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        for _ in 0..10 {
            // SAFETY: one producer at a time, in turn.
            unsafe { ring.producer() }.push(0, 0, 0, &[]);
        }
        let observer = ring.observer();
        // Alive: 6..=9 of the ten; a reader at 8 has lost nothing.
        assert_eq!(sequences(&read_all(&mut observer.reader_at(8))), [8, 9]);
        // A reader at 2 is told that 2..=5 are gone, then reads the rest.
        assert_eq!(
            sequences(&read_all(&mut observer.reader_at(2))),
            [-4, 6, 7, 8, 9]
        );
        // A reader ahead of the ring reads nothing, and is not behind when the ring gets there.
        let mut ahead = observer.reader_at(10);
        assert_eq!(ahead.poll(), Read::Empty);
        unsafe { ring.producer() }.push(0, 0, 0, &[]);
        assert!(matches!(ahead.poll(), Read::Record(record) if record.sequence == 10));
    }

    #[test]
    fn a_ring_can_be_split_again_and_goes_on_from_where_it_was() {
        let slots = four();
        let mut ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        {
            let (mut producer, _consumer, _observer) = ring.split();
            producer.push(0, 0, 0, &[]);
            producer.push(0, 0, 0, &[]);
        }
        let (mut producer, _consumer, observer) = ring.split();
        assert_eq!(producer.push(0, 0, 0, &[]), Pushed::Stored(2));
        assert_eq!(sequences(&read_all(&mut observer.reader())), [0, 1, 2]);
    }

    /// A record whose every field is a function of its sequence number, so that a record put
    /// together from two writes is seen as one.
    fn payload(sequence: u64) -> (u8, u16, u64, [u64; 2]) {
        (
            sequence as u8,
            (sequence.wrapping_mul(7)) as u16,
            sequence.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            [sequence ^ 0xAAAA_AAAA_AAAA_AAAA, !sequence],
        )
    }

    fn check(record: &Record<2>) {
        let (level, source, timestamp, args) = payload(record.sequence);
        assert_eq!(
            (record.level, record.source, record.timestamp, record.args),
            (level, source, timestamp, args),
            "record {} is not one write",
            record.sequence
        );
    }

    /// What one reader has been told, held against the cursor it keeps. A reader's cursor must
    /// move by exactly one for a record and by exactly `missed` for a gap, so a record counted
    /// twice or a gap that hides one is a cursor that disagrees.
    #[derive(Default)]
    struct Watch {
        /// Where the reader's cursor was when it started reading.
        start: Option<u64>,
        seen: u64,
        lost: u64,
    }

    impl Watch {
        fn read(&mut self, reader: &mut Reader<'_, 2>) -> Read<2> {
            let before = reader.cursor();
            let read = reader.poll();
            let after = reader.cursor().expect("a read leaves a cursor");
            match read {
                Read::Record(record) => {
                    check(&record);
                    if let Some(before) = before {
                        assert_eq!(
                            record.sequence, before,
                            "a reader sees the sequence in order"
                        );
                    }
                    assert_eq!(after, record.sequence + 1);
                    self.start.get_or_insert(record.sequence);
                    self.seen += 1;
                }
                Read::Lost { missed } => {
                    assert!(missed >= 1);
                    if let Some(before) = before {
                        assert_eq!(after, before + missed, "a gap is exactly what was skipped");
                    }
                    self.start.get_or_insert(after - missed);
                    self.lost += missed;
                }
                Read::Empty => {
                    if let Some(before) = before {
                        assert_eq!(after, before, "nothing read, nothing moved");
                    }
                    self.start.get_or_insert(after);
                }
            }
            read
        }
    }

    /// A small deterministic generator, so a failing seed is a failing seed everywhere.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// The model: one thread plays the producer's micro-steps (open, one word at a time is one
    /// `fill`, close) and the readers' reads in a random order, so a reader looks in the middle of
    /// a write at every point the protocol has one. Whatever the order, a reader sees records in
    /// sequence, every record whole, and a gap exactly where records were overwritten.
    #[test]
    fn whatever_the_interleaving_a_reader_sees_whole_records_in_order_with_gaps_where_they_were_lost(
    ) {
        for seed in 1..=300u64 {
            let mut rng = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1);
            let slots = [const { Slot::<2>::new() }; 5];
            let mut ring = ring_over(&slots, FullPolicy::OverwriteOldest);
            let (mut producer, _consumer, observer) = ring.split();
            let mut readers: Vec<(Reader<'_, 2>, Watch)> = (0..3)
                .map(|_| (observer.reader(), Watch::default()))
                .collect();
            let mut written = 0u64;
            // 0 = idle, 1 = open, 2 = filled
            let mut phase = 0u8;
            let total = 200u64;
            while written < total {
                match rng.next() % 4 {
                    0 | 1 => match phase {
                        0 => {
                            producer.open();
                            phase = 1;
                        }
                        1 => {
                            let (level, source, timestamp, args) = payload(written);
                            producer.fill(level, source, timestamp, &args);
                            phase = 2;
                        }
                        _ => {
                            producer.close();
                            written += 1;
                            phase = 0;
                        }
                    },
                    _ => {
                        let pick = (rng.next() % 3) as usize;
                        let (reader, watch) = &mut readers[pick];
                        watch.read(reader);
                    }
                }
            }
            // Drain: each reader ends at the last record, and every record from where it started
            // is either one it saw or one it was told it missed.
            for (reader, watch) in &mut readers {
                while watch.read(reader) != Read::Empty {}
                assert_eq!(
                    reader.cursor(),
                    Some(total),
                    "seed {seed}: the reader reached the end"
                );
                let start = watch.start.expect("the reader read at least once");
                assert_eq!(
                    watch.seen + watch.lost,
                    total - start,
                    "seed {seed}: every record from the start is seen or counted lost"
                );
            }
        }
    }

    /// Real threads: a producer writes as fast as it can while three readers read, and every
    /// record any reader returns is whole and in order.
    #[test]
    fn under_real_threads_every_record_a_reader_returns_is_whole_and_in_order() {
        use std::sync::atomic::AtomicBool;
        const TOTAL: u64 = 300_000;
        let slots = [const { Slot::<2>::new() }; 8];
        let mut ring = ring_over(&slots, FullPolicy::OverwriteOldest);
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let (mut producer, _consumer, observer) = ring.split();
            let readers: Vec<_> = (0..3)
                .map(|_| {
                    let done = &done;
                    scope.spawn(move || {
                        let mut reader = observer.reader();
                        let (mut previous, mut seen, mut lost) = (None::<u64>, 0u64, 0u64);
                        loop {
                            // `done` is read BEFORE the poll. A reader that polled, found
                            // nothing, and only then looked at `done` could be told the producer
                            // had finished by a producer that had written a hundred thousand more
                            // records since the poll, and stop with them unread. Read first, an
                            // `Empty` after a `done` is the end: every write happened before the
                            // flag, and the poll that follows sees them all.
                            let finished = done.load(Ordering::Acquire);
                            match reader.poll() {
                                Read::Record(record) => {
                                    check(&record);
                                    if let Some(previous) = previous {
                                        assert_eq!(
                                            record.sequence,
                                            previous + 1,
                                            "a record that follows a record is the next one"
                                        );
                                    }
                                    previous = Some(record.sequence);
                                    seen += 1;
                                }
                                Read::Lost { missed } => {
                                    lost += missed;
                                    previous = None;
                                }
                                Read::Empty => {
                                    if finished {
                                        break;
                                    }
                                    std::hint::spin_loop();
                                }
                            }
                        }
                        (seen, lost, reader.cursor())
                    })
                })
                .collect();
            for sequence in 0..TOTAL {
                let (level, source, timestamp, args) = payload(sequence);
                producer.push(level, source, timestamp, &args);
            }
            done.store(true, Ordering::Release);
            for reader in readers {
                let (seen, lost, cursor) = reader.join().expect("a reader thread");
                assert!(seen > 0, "a reader read something");
                assert!(
                    seen + lost <= TOTAL,
                    "a reader never counts more than was written"
                );
                assert_eq!(
                    cursor,
                    Some(TOTAL),
                    "a reader that is told it is caught up is"
                );
            }
        });
    }
}
