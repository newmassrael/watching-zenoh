// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's outbound records as upstream's transmission pipeline holds its batches
//! (`link-pipeline`, `docs/design/link-buffer-supply.md` section 4.1): what a
//! [`TxRegion`](super::records::TxRegion) lends from where its memory is lanes of blocks of the
//! heap ([`TxRegion::lanes`](super::records::TxRegion::lanes)).
//!
//! Before the link's session is established each record is a block of its own, let go once
//! written, as upstream writes each handshake message from a batch of its own
//! (`io/zenoh-transport/src/unicast/link.rs` @ `let mut batch = WBatch::new(self.inner.config.batch);`),
//! but for the first of a link that opens a session: a handshake writes one message at a time, and
//! its block is made with the link and kept until the shape, so the heap refuses the link and
//! never a message of the handshake, whose loss only the handshake's deadline would tell.
//! At Established the records take the queue's shape ([`TxLanes::shape`]): a lane of blocks for
//! each priority where the session negotiated QoS, and one of the default priority's size
//! otherwise (`io/zenoh-transport/src/common/pipeline.rs` @ `let size_iter = if priority.len() == 1 {`).
//! Each block is a frame of the negotiated batch, made at the shape under `init` and the first time
//! its lane wants one under `lazy` (`io/zenoh-transport/src/common/pipeline.rs` @
//! `None if self.batch_allocs < self.batch_config.0 => {`), and kept for the link's life.
//!
//! Records leave a lane in the order they were lent. The reader takes the highest priority whose
//! oldest record is published (`io/zenoh-transport/src/common/pipeline.rs` @
//! `while let Some(prio) = self.status.get_pending() {`), a record it took in part before any other,
//! and a record lent last ([`TxLane::LAST`]) once nothing else is lent or published. A fence
//! ([`TxLanes::fence`]) keeps the control lane and the others in the order they were published in
//! until what was published before it has left.
//!
//! The book is moved under a hold each side takes for a few loads and stores, as the ring's is
//! (`crate::tx_ring`); a block's bytes are written by the writer while it is reserved and
//! read by the reader while it takes it, outside the hold, and the heap is reached outside it.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::cmp::min;
use core::sync::atomic::Ordering;

use crate::byte_cells::CellFlag;
#[cfg(feature = "link-loss-count")]
use crate::link::LostFrames;
use crate::link::{Carried, QueueAllocation, TxLent, TxQueueShape, TxSlot, TxSlotGrant};
use crate::qos::Priority;
use crate::tx_ring::{Clear, Marked, Through, RING_RECORDS};

use super::records::{heap_cells, TxLane};

/// The most batches one lane holds: upstream's bound on a queue size
/// (`crate::link::TxQueueShape::sizes`).
const LANE_MOST: usize = 16;

/// What became of a block's record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// No record: the block is free to lend.
    Free,
    /// The writer's, being written.
    Reserved,
    /// The reader's to take, its wire bytes `from .. end` of the block.
    Published { from: usize, end: usize },
}

/// The lane of a loose block: one lent before the lanes are shaped, or lent last.
const LOOSE: usize = usize::MAX;

/// The place of the block a handshake's messages are written in ([`Book::handshakes`]): the first
/// loose one, which every lend of a loose record takes where it is free.
const HANDSHAKE: usize = 0;

/// One block of the heap and the record in it.
struct Block {
    /// The bytes: none for a lane's block not made yet and for a loose block that holds no record,
    /// but for the handshake's ([`Book::handshakes`]).
    bytes: Vec<UnsafeCell<u8>>,
    /// The lane the block belongs to, `LOOSE` for none.
    lane: usize,
    state: State,
    /// The bytes the record may hold: what was lent of the block.
    room: usize,
    /// When the record was lent, counted over every record of the link.
    lent_at: u64,
    /// When the record was published, in the same count.
    published_at: u64,
    /// What the writer marked the record with as it published it.
    mark: u8,
    /// Whether the record leaves behind every other ([`TxLane::LAST`]).
    last: bool,
    /// What the frame in the record carries, for the count of what is dropped unwritten.
    carried: Carried,
}

impl Block {
    /// A block of `lane` over `bytes`, which holds no record.
    const fn of(lane: usize, bytes: Vec<UnsafeCell<u8>>) -> Self {
        Self {
            bytes,
            lane,
            state: State::Free,
            room: 0,
            lent_at: 0,
            published_at: 0,
            mark: 0,
            last: false,
            carried: Carried::NONE,
        }
    }

    /// Whether the block holds a record, lent or published.
    fn live(&self) -> bool {
        self.state != State::Free
    }

    /// The first byte of the block.
    fn base(&self) -> *mut u8 {
        self.bytes.as_ptr().cast::<u8>().cast_mut()
    }
}

/// The blocks of a link and where its lanes stand.
struct Book {
    blocks: Vec<Block>,
    /// How many lanes the records were shaped into: none before the shape.
    lanes: usize,
    /// The bytes of a lane's block: the frame of the negotiated batch.
    block_len: usize,
    /// The bytes a loose record holds at most: the session's batch, or the handshake's room where
    /// that is wider.
    record_len: usize,
    /// Whether the first loose block, made with the link, is kept between its records: until the
    /// shape, on a link that opens a session.
    handshakes: bool,
    /// The count the next record is lent or published at.
    next: u64,
    /// The count below which a record of another lane than the control one was published before
    /// the fence ([`TxLanes::fence`]) and still holds it: zero while none does.
    fence: u64,
    /// The block the reader took part of, and how many of its wire bytes.
    part: Option<(usize, usize)>,
    /// What was dropped unwritten since it was last taken ([`TxLanes::take_unwritten`]).
    #[cfg(feature = "link-loss-count")]
    unwritten: LostFrames,
}

/// What a lend found: the block's place, and the bytes of the heap it is made of first, if any.
struct Pick {
    at: usize,
    make: Option<usize>,
}

/// The oldest record of the loose ones and of each lane: one place more than the lanes.
const FRONTS: usize = Priority::NUM.wrapping_add(1);

/// The place of the control lane's oldest among [`FRONTS`]: behind the loose records', ahead of
/// every other lane's.
const CONTROL: usize = 1;

impl Book {
    fn shaped(&self) -> bool {
        self.lanes > 0
    }

    /// The lane a record of `priority` goes in.
    fn lane_of(&self, priority: Priority) -> usize {
        if self.lanes > 1 {
            usize::from(priority.wire_byte())
        } else {
            0
        }
    }

    /// The place of `block`'s lane among [`FRONTS`]: the loose records' first.
    fn place_of(block: &Block) -> usize {
        if block.lane == LOOSE {
            0
        } else {
            block.lane.saturating_add(1)
        }
    }

    /// When the oldest published record of each place was published, `u64::MAX` where it has none.
    fn published(&self) -> [u64; FRONTS] {
        let mut oldest = [u64::MAX; FRONTS];
        for block in &self.blocks {
            if let State::Published { .. } = block.state {
                if let Some(at) = oldest.get_mut(Self::place_of(block)) {
                    *at = min(*at, block.published_at);
                }
            }
        }
        oldest
    }

    /// When the oldest published record of another lane than the control one was published.
    fn oldest_data(published: &[u64; FRONTS]) -> u64 {
        published
            .iter()
            .skip(CONTROL.wrapping_add(1))
            .fold(u64::MAX, |oldest, &at| min(oldest, at))
    }

    /// The places whose records wait now for a record published before them. While the fence holds,
    /// the control lane and the others leave in the order they were published in, since one count
    /// stands for every fence that was raised: the data published before a control record, that
    /// record ahead of the data published after it, whatever its lane, and so on to the fence.
    /// So whichever side has the older record is bounded by the other's.
    ///
    /// A lane is read by its oldest published record and not by its front, which may still be
    /// lent: what the fence is owed there leaves once the front has, so the front goes with it.
    fn waiting(&self) -> [bool; FRONTS] {
        let mut waits = [false; FRONTS];
        if self.fence == 0 {
            return waits;
        }
        let published = self.published();
        let control = published.get(CONTROL).copied().unwrap_or(u64::MAX);
        let data = Self::oldest_data(&published);
        let before = if control < data {
            data
        } else {
            min(control, self.fence)
        };
        for (waits, at) in waits.iter_mut().zip(published).skip(CONTROL) {
            *waits = at >= before;
        }
        waits
    }

    /// The most bytes a record holds now.
    fn record_room(&self) -> usize {
        if self.shaped() {
            self.block_len
        } else {
            self.record_len
        }
    }

    /// The free block a record of `room` bytes in `lane` takes: a lane's block made already
    /// before one not made yet, which is made the length of a block; a loose one, made the
    /// record's length but for the handshake's, where the lanes are not shaped or the record is
    /// last.
    fn free_for(&self, lane: TxLane, room: usize) -> Option<Pick> {
        if let Some(priority) = lane.priority().filter(|_| self.shaped()) {
            let lane = self.lane_of(priority);
            let mut unmade = None;
            for (at, block) in self.blocks.iter().enumerate() {
                if block.lane != lane || block.live() {
                    continue;
                }
                if !block.bytes.is_empty() {
                    return Some(Pick { at, make: None });
                }
                unmade = unmade.or(Some(at));
            }
            return unmade.map(|at| Pick {
                at,
                make: Some(self.block_len),
            });
        }
        self.blocks
            .iter()
            .enumerate()
            .find(|(_, block)| block.lane == LOOSE && !block.live())
            .map(|(at, block)| Pick {
                at,
                make: (block.bytes.len() < room).then_some(room),
            })
    }

    /// How many blocks a record in `lane` could be lent ([`Self::free_for`]): the free blocks of
    /// its lane once the records are shaped, the free loose ones before.
    fn frees_for(&self, lane: TxLane) -> usize {
        let of = match lane.priority().filter(|_| self.shaped()) {
            Some(priority) => self.lane_of(priority),
            None => LOOSE,
        };
        self.blocks
            .iter()
            .filter(|block| block.lane == of && !block.live())
            .count()
    }

    /// Reserve the block at `at` for a record of `room` bytes, lent last where `last` says.
    fn reserve(&mut self, at: usize, room: usize, last: bool) {
        let lent_at = self.next;
        self.next = self.next.wrapping_add(1);
        if let Some(block) = self.blocks.get_mut(at) {
            block.state = State::Reserved;
            block.room = room;
            block.lent_at = lent_at;
            block.mark = 0;
            block.last = last;
        }
    }

    /// The block at `at`, where the writer holds its record.
    fn reserved(&self, at: usize) -> Option<&Block> {
        self.blocks
            .get(at)
            .filter(|block| block.state == State::Reserved)
    }

    /// The record at `at` is gone: its block free, and a loose block's bytes handed back to be let
    /// go outside the hold, but for the handshake's.
    fn forget(&mut self, at: usize) -> Vec<UnsafeCell<u8>> {
        if self.part.is_some_and(|(taking, _)| taking == at) {
            self.part = None;
        }
        let kept = self.handshakes && at == HANDSHAKE;
        let Some(block) = self.blocks.get_mut(at) else {
            return Vec::new();
        };
        block.state = State::Free;
        block.room = 0;
        block.last = false;
        let gone = if block.lane == LOOSE && !kept {
            core::mem::take(&mut block.bytes)
        } else {
            Vec::new()
        };
        // A fence passed holds nothing, and nothing published later comes below it.
        if self.fence != 0 && Self::oldest_data(&self.published()) >= self.fence {
            self.fence = 0;
        }
        gone
    }

    /// The record the reader takes next, where it is published: the one it took part of, else the
    /// oldest of the loose records lent before the lanes, else the oldest of the highest lane whose
    /// oldest is published and waits for no fence ([`Self::waiting`]), and a record lent last once
    /// no other is lent or published.
    fn first(&self) -> Option<usize> {
        if let Some((at, _)) = self.part {
            return Some(at);
        }
        // The oldest record of the loose ones and of each lane, in the order they are taken.
        let mut fronts: [Option<(u64, usize)>; FRONTS] = [None; FRONTS];
        let mut last: Option<(u64, usize)> = None;
        let mut others = false;
        for (at, block) in self.blocks.iter().enumerate() {
            if !block.live() {
                continue;
            }
            let held = (block.lent_at, at);
            let front = if block.last {
                &mut last
            } else {
                others = true;
                match fronts.get_mut(Self::place_of(block)) {
                    Some(front) => front,
                    None => continue,
                }
            };
            if front.is_none_or(|(oldest, _)| held.0 < oldest) {
                *front = Some(held);
            }
        }
        let published = |at: usize| {
            self.blocks
                .get(at)
                .is_some_and(|block| matches!(block.state, State::Published { .. }))
        };
        if let Some(at) = fronts
            .iter()
            .zip(self.waiting())
            .filter(|&(_, waits)| !waits)
            .filter_map(|(front, _)| front.map(|(_, at)| at))
            .find(|&at| published(at))
        {
            return Some(at);
        }
        last.map(|(_, at)| at)
            .filter(|&at| !others && published(at))
    }

    /// Whether the record at `at` is reserved and the oldest of every record lent or published.
    fn leads(&self, at: usize) -> bool {
        let Some(lent_at) = self.reserved(at).map(|block| block.lent_at) else {
            return false;
        };
        !self
            .blocks
            .iter()
            .any(|block| block.live() && block.lent_at < lent_at)
    }

    /// The reader took `taken` more bytes of the record at `at`, `whole` where that was the rest,
    /// and the rest `stands` with a write posted from where it lies: what a whole loose record's
    /// block lets go, to be let go outside the hold. A record begun, or whose rest stands, is the
    /// reader's next until it is taken whole.
    fn took(&mut self, at: usize, taken: usize, whole: bool, stands: bool) -> Vec<UnsafeCell<u8>> {
        if whole {
            return self.forget(at);
        }
        if taken > 0 || stands {
            let before = self.part.map_or(0, |(_, part)| part);
            self.part = Some((at, before.saturating_add(taken)));
        }
        Vec::new()
    }
}

/// The records of a link whose batches are blocks of the heap, in lanes once shaped.
pub(super) struct TxLanes<F: CellFlag> {
    book: UnsafeCell<Book>,
    /// Whether a side is moving the book now.
    held: F,
    /// Whether a reader is taking a record now.
    reading: F,
}

impl<F: CellFlag> TxLanes<F> {
    /// The records of a link whose loose records hold `record_len` bytes at most, before its
    /// queue is shaped: room for the records a session holds on its link at once, none made yet
    /// but the handshake's of a link that `handshakes`; `None` when the heap has no room for them.
    pub(super) fn new(record_len: usize, handshakes: bool) -> Option<Self> {
        let mut blocks = Vec::new();
        blocks.try_reserve_exact(RING_RECORDS).ok()?;
        blocks.extend((0..RING_RECORDS).map(|_| Block::of(LOOSE, Vec::new())));
        if let Some(block) = blocks.get_mut(HANDSHAKE).filter(|_| handshakes) {
            block.bytes = heap_cells(record_len)?;
        }
        Some(Self {
            book: UnsafeCell::new(Book {
                blocks,
                lanes: 0,
                block_len: 0,
                record_len,
                handshakes,
                next: 0,
                fence: 0,
                part: None,
                #[cfg(feature = "link-loss-count")]
                unwritten: LostFrames::NONE,
            }),
            held: F::new(false),
            reading: F::new(false),
        })
    }

    /// Move the book with `f`, under the hold.
    fn with_book<R>(&self, f: impl FnOnce(&mut Book) -> R) -> R {
        while !self.held.take() {
            core::hint::spin_loop();
        }
        // SAFETY: the hold is this side's until the store below, so nothing else reaches the
        // book, and `f` is handed no way back to the lanes.
        let answer = f(unsafe { &mut *self.book.get() });
        self.held.store(false, Ordering::Release);
        answer
    }

    /// The most bytes one record holds now: a loose record's before the shape, a block's after.
    pub(super) fn record_len(&self) -> usize {
        self.with_book(|book| book.record_room())
    }

    /// How many records of the longest the link holds at once.
    pub(super) fn records(&self) -> usize {
        self.with_book(|book| {
            if book.shaped() {
                book.blocks
                    .iter()
                    .filter(|block| block.lane != LOOSE)
                    .count()
            } else {
                RING_RECORDS
            }
        })
    }

    /// Take the shape of the established session's queue: `shape`'s lanes, each block the frame of
    /// its batch, `block_len` bytes (the loose records' length where the framing bounds no frame,
    /// and never more), made now under `init`. Once: a link is shaped by the session it was
    /// established for. A heap with no room for the book leaves the records loose, and one with no
    /// room for a block under `init` leaves that block to be made when it is first wanted.
    pub(super) fn shape(&self, shape: &TxQueueShape, block_len: Option<usize>) {
        let (lanes, record_len) = self.with_book(|book| (book.lanes, book.record_len));
        let block_len = block_len.map_or(record_len, |len| min(len, record_len));
        if lanes > 0 || block_len == 0 {
            return;
        }
        let lanes = if shape.qos { Priority::NUM } else { 1 };
        let default = usize::from(Priority::DEFAULT.wire_byte());
        let size = |lane: usize| {
            let at = if shape.qos { lane } else { default };
            shape
                .sizes
                .get(at)
                .copied()
                .unwrap_or(1)
                .clamp(1, LANE_MOST)
        };
        let count = (0..lanes).map(size).fold(0usize, usize::saturating_add);
        let mut fresh = Vec::new();
        let mut made = Vec::new();
        if fresh
            .try_reserve_exact(RING_RECORDS.saturating_add(count))
            .is_err()
            || made.try_reserve_exact(count).is_err()
        {
            return;
        }
        let init = shape.pipeline.allocation == QueueAllocation::Init;
        for lane in 0..lanes {
            for _ in 0..size(lane) {
                let bytes = if init {
                    heap_cells(block_len).unwrap_or_default()
                } else {
                    Vec::new()
                };
                made.push(Block::of(lane, bytes));
            }
        }
        let handshakes = self.with_book(|book| {
            if book.shaped() {
                return Vec::new();
            }
            fresh.append(&mut book.blocks);
            fresh.append(&mut made);
            core::mem::swap(&mut book.blocks, &mut fresh);
            book.lanes = lanes;
            book.block_len = block_len;
            // The handshake is over: its block goes, now or as its last record does.
            book.handshakes = false;
            match book.blocks.get_mut(HANDSHAKE) {
                Some(block) if !block.live() => core::mem::take(&mut block.bytes),
                _ => Vec::new(),
            }
        });
        drop(handshakes);
    }

    /// Lend a record for a frame of `want` bytes behind `headroom` bytes, in `lane`, held to the
    /// longest record: `None` where it would hold no byte of frame past the headroom, the lane has
    /// no block free and has made as many as its size, or the heap refuses a block it makes.
    pub(super) fn lend(&self, want: usize, headroom: usize, lane: TxLane) -> Option<TxLent> {
        let (pick, room) = self.with_book(|book| {
            let room = min(headroom.saturating_add(want), book.record_room());
            if room <= headroom {
                return None;
            }
            let pick = book.free_for(lane, room)?;
            book.reserve(pick.at, room, lane.priority().is_none());
            Some((pick, room))
        })?;
        // The block is reserved, so no other lend takes it while the heap is asked for its bytes.
        let made = match pick.make {
            Some(len) => match heap_cells(len) {
                Some(bytes) => Some(bytes),
                None => {
                    drop(self.with_book(|book| book.forget(pick.at)));
                    return None;
                }
            },
            None => None,
        };
        let base = self.with_book(|book| {
            let block = book.blocks.get_mut(pick.at)?;
            if let Some(bytes) = made {
                block.bytes = bytes;
            }
            (block.state == State::Reserved).then(|| block.base())
        })?;
        Some(TxLent {
            grant: TxSlotGrant {
                slot: slot_name(pick.at),
                headroom,
            },
            base,
            len: room,
        })
    }

    /// [`Self::lend`] where the lanes owe the reader nothing
    /// ([`TxRegion::lend_clear`](super::records::TxRegion::lend_clear)).
    pub(super) fn lend_clear(&self, want: usize, headroom: usize, lane: TxLane) -> Clear<TxLent> {
        if self.owes() {
            return Clear::Owed;
        }
        self.lend(want, headroom, lane)
            .map_or(Clear::Full, Clear::Granted)
    }

    /// Whether a frame as long as the longest record would be lent in `lane` now.
    pub(super) fn has_room(&self, lane: TxLane) -> bool {
        self.with_book(|book| {
            let room = book.record_room();
            room > 0 && book.free_for(lane, room).is_some()
        })
    }

    /// Whether `frames` frames as long as the longest would be lent in `lane` now, one after
    /// another: as many blocks free for them, of the lane's own once the records are shaped and
    /// loose before.
    pub(super) fn has_room_for_frames(&self, frames: usize, lane: TxLane) -> bool {
        self.with_book(|book| {
            let room = book.record_room();
            room > 0 && frames != 0 && book.frees_for(lane) >= frames
        })
    }

    /// The reserved record lent as `slot`: its place, its first byte and its room.
    fn lent(&self, slot: TxSlot) -> Option<(usize, *mut u8, usize)> {
        let at = usize::try_from(slot.0).ok()?;
        self.with_book(|book| {
            book.reserved(at)
                .map(|block| (at, block.base(), block.room))
        })
    }

    /// [`TxRegion::read`](super::records::TxRegion::read) of a record of the lanes.
    pub(super) fn read<T>(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Option<T> {
        let (_, base, room) = self.lent(slot)?;
        let end = start.checked_add(len)?;
        // SAFETY: the record is the writer's, lent `room` bytes from `base`, which stay where they
        // are while it holds it; `start .. end` is inside them.
        (end <= room).then(|| read(unsafe { core::slice::from_raw_parts(base.add(start), len) }))
    }

    /// Let the record lent as `slot` go unsent.
    pub(super) fn abort(&self, slot: TxSlot) {
        if let Some((at, _, _)) = self.lent(slot) {
            drop(self.with_book(|book| book.forget(at)));
        }
    }

    /// [`TxRegion::publish`](super::records::TxRegion::publish) of a record of the lanes: the
    /// record handed to `write` at once where it is the one the reader would take next, a record of
    /// a higher lane or one taken in part leaving before it.
    pub(super) fn publish(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        marked: impl Into<Marked>,
        seal: impl FnOnce(&mut [u8], usize, usize, bool) -> Option<(usize, usize)>,
        write: impl FnOnce(&[u8]) -> usize,
    ) -> Option<Through> {
        let marked = marked.into();
        let (at, base, room) = self.lent(slot)?;
        // SAFETY: the record is the writer's, lent `room` bytes from `base`, which no reader
        // reaches until it is published below and which stay where they are while it is lent.
        let bytes = unsafe { core::slice::from_raw_parts_mut(base, room) };
        let sealed = start
            .checked_add(len)
            .filter(|&end| end <= room)
            .and_then(|end| seal(bytes, start, end, self.with_book(|book| book.leads(at))))
            .filter(|&(from, to)| from < to && to <= room);
        let Some((from, end)) = sealed else {
            drop(self.with_book(|book| book.forget(at)));
            return None;
        };
        // The reader's flag is taken before the record is published, so where it is this call's no
        // reader takes the record between its publishing and its writing here.
        let reading = self.reading.take();
        let (leads, owes) = self.with_book(|book| {
            let published_at = book.next;
            book.next = book.next.wrapping_add(1);
            if let Some(block) = book.blocks.get_mut(at) {
                block.state = State::Published { from, end };
                block.published_at = published_at;
                block.mark = marked.mark;
                block.carried = marked.carried;
            }
            let first = book.first();
            (first == Some(at), first.is_some())
        });
        let published = end.wrapping_sub(from);
        if !(reading && leads) {
            if reading {
                self.reading.store(false, Ordering::Release);
            }
            return Some(Through {
                published,
                taken: None,
                owes,
            });
        }
        // SAFETY: the record is published and `reading` makes this call its one reader until it is
        // let go below; `from .. end` is inside the record's room.
        let rest = unsafe { core::slice::from_raw_parts(base.add(from), published) };
        let taken = min(write(rest), published);
        let (gone, owes) = self.with_book(|book| {
            let gone = book.took(at, taken, taken == published, false);
            (gone, book.first().is_some())
        });
        self.reading.store(false, Ordering::Release);
        drop(gone);
        Some(Through {
            published,
            taken: Some(taken),
            owes,
        })
    }

    /// [`TxRegion::send_now`](super::records::TxRegion::send_now) of a record of the lanes.
    pub(super) fn send_now<T>(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        send: impl FnOnce(&[u8]) -> T,
    ) -> Option<T> {
        let (at, base, room) = self.lent(slot)?;
        let sent = start
            .checked_add(len)
            .filter(|&end| start < end && end <= room)
            .map(|end| {
                // SAFETY: as `Self::publish`'s; `start .. end` is inside the record's room.
                send(unsafe {
                    core::slice::from_raw_parts(base.add(start), end.wrapping_sub(start))
                })
            });
        drop(self.with_book(|book| book.forget(at)));
        sent
    }

    /// The mark of the record the reader takes next, where it is published.
    pub(super) fn first_mark(&self) -> Option<u8> {
        self.with_book(|book| {
            book.first()
                .and_then(|at| book.blocks.get(at))
                .map(|block| block.mark)
        })
    }

    /// Hand `write` what is left of the record the reader takes next, and count as many as it
    /// answers it took, no more than it was handed: the bytes taken, zero where no record is
    /// published to take or another reader is taking.
    pub(super) fn write_first(&self, write: impl FnOnce(&[u8]) -> usize) -> usize {
        self.write_first_posted(|rest| Some(write(rest)))
    }

    /// [`Self::write_first`] for a writer that may leave the rest with its stream, a write posted
    /// from where the bytes lie that completes later (`None`): the record stays the reader's next,
    /// as one taken in part does, so the next call hands `write` the same rest where it lies.
    pub(super) fn write_first_posted(&self, write: impl FnOnce(&[u8]) -> Option<usize>) -> usize {
        if !self.reading.take() {
            return 0;
        }
        let begun = self.with_book(|book| {
            let at = book.first()?;
            let block = book.blocks.get(at)?;
            let State::Published { from, end } = block.state else {
                return None;
            };
            let part = book
                .part
                .filter(|&(taking, _)| taking == at)
                .map_or(0, |(_, part)| part);
            Some((at, block.base(), from.saturating_add(part), end))
        });
        let Some((at, base, from, end)) = begun.filter(|&(_, _, from, end)| from < end) else {
            self.reading.store(false, Ordering::Release);
            return 0;
        };
        let rest_len = end.wrapping_sub(from);
        // SAFETY: the record is published: the writer reaches none of its bytes, and `reading`
        // makes this the one reader until it is let go below; `from .. end` is inside the block.
        let rest = unsafe { core::slice::from_raw_parts(base.add(from), rest_len) };
        let answer = write(rest);
        let taken = min(answer.unwrap_or(0), rest_len);
        let gone = self.with_book(|book| book.took(at, taken, taken == rest_len, answer.is_none()));
        self.reading.store(false, Ordering::Release);
        drop(gone);
        taken
    }

    /// Hold every control record published from now on behind the records published so far, and
    /// what is published after it behind that record
    /// ([`TxRegion::fence`](super::records::TxRegion::fence)). Lanes shaped into one keep that
    /// order already, and so do lanes with no record published but control ones.
    pub(super) fn fence(&self) {
        self.with_book(|book| {
            if book.lanes > 1 && Book::oldest_data(&book.published()) != u64::MAX {
                book.fence = book.next;
            }
        });
    }

    /// Whether a published record waits to be taken.
    pub(super) fn owes(&self) -> bool {
        self.with_book(|book| book.first().is_some())
    }

    /// Drop unwritten the record the reader takes next, where one is published to take: how many
    /// bytes were left of it.
    pub(super) fn drop_first(&self) -> Option<usize> {
        #[cfg(feature = "link-loss-count")]
        let carried = self.with_book(|book| {
            book.first()
                .and_then(|at| book.blocks.get(at))
                .map(|block| block.carried)
        });
        let left = self.write_first(<[u8]>::len);
        if left == 0 {
            return None;
        }
        #[cfg(feature = "link-loss-count")]
        if let Some(carried) = carried {
            self.with_book(|book| book.unwritten.add(carried, left));
        }
        Some(left)
    }

    /// The published record named `slot` carries `carried` from here on
    /// ([`TxRing::carries`](crate::tx_ring::TxRing::carries)).
    #[cfg(feature = "link-loss-count")]
    pub(super) fn carries(&self, slot: TxSlot, carried: Carried) {
        self.with_book(|book| {
            let block = usize::try_from(slot.0)
                .ok()
                .and_then(|at| book.blocks.get_mut(at));
            if let Some(block) = block {
                if matches!(block.state, State::Published { .. }) {
                    block.carried = carried;
                }
            }
        });
    }

    /// What was dropped unwritten since this was last asked.
    #[cfg(feature = "link-loss-count")]
    pub(super) fn take_unwritten(&self) -> LostFrames {
        self.with_book(|book| core::mem::replace(&mut book.unwritten, LostFrames::NONE))
    }
}

/// The name of the record in the block at `at`.
fn slot_name(at: usize) -> TxSlot {
    TxSlot(u32::try_from(at).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::link::TxPipeline;
    use core::cell::Cell;

    /// The queue of an established session: `qos` and each lane's `size`, `allocation`.
    fn shape(qos: bool, size: usize, allocation: QueueAllocation) -> TxQueueShape {
        TxQueueShape {
            sizes: [size; Priority::NUM],
            qos,
            batch_bytes: 64,
            queue_unit_bytes: 64,
            pipeline: TxPipeline {
                allocation,
                ..TxPipeline::DEFAULT
            },
        }
    }

    /// Lanes of loose records of 128 bytes, shaped into blocks of 64.
    fn shaped(qos: bool, size: usize, allocation: QueueAllocation) -> TxLanes<Cell<bool>> {
        let lanes = TxLanes::new(128, false).expect("the book");
        lanes.shape(&shape(qos, size, allocation), Some(64));
        lanes
    }

    /// How many of the lanes' blocks hold bytes of the heap.
    fn made(lanes: &TxLanes<Cell<bool>>) -> usize {
        lanes.with_book(|book| {
            book.blocks
                .iter()
                .filter(|block| block.lane != LOOSE && !block.bytes.is_empty())
                .count()
        })
    }

    /// How many loose blocks hold bytes of the heap.
    fn loose_held(lanes: &TxLanes<Cell<bool>>) -> usize {
        lanes.with_book(|book| {
            book.blocks
                .iter()
                .filter(|block| block.lane == LOOSE && !block.bytes.is_empty())
                .count()
        })
    }

    /// Lend a record of `priority` and publish `byte` in it.
    fn put(lanes: &TxLanes<Cell<bool>>, priority: Priority, byte: u8) -> TxSlot {
        let lent = lanes
            .lend(1, 0, TxLane::of(priority))
            .expect("a record in the lane");
        // SAFETY: the record was lent just now, `lent.len` bytes from `lent.base`.
        unsafe { lent.base.write(byte) };
        lanes
            .publish(
                lent.grant.slot,
                0,
                1,
                0,
                |_, from, end, _| Some((from, end)),
                |_| 0,
            )
            .expect("published");
        lent.grant.slot
    }

    /// Every byte the reader takes, record after record.
    fn drain(lanes: &TxLanes<Cell<bool>>) -> Vec<u8> {
        let mut out = Vec::new();
        while lanes.write_first(|rest| {
            out.extend_from_slice(rest);
            rest.len()
        }) > 0
        {}
        out
    }

    /// Under `init` every block of every lane is made at the shape, and a burst makes none after
    /// it. Turned red by a shape that makes nothing under `init` (`TxLanes::shape`), or by a lend
    /// that makes a block where a made one is free (`Book::free_for`).
    #[test]
    fn an_init_queue_makes_every_block_at_its_shape_and_none_after() {
        let lanes = shaped(true, 3, QueueAllocation::Init);
        assert_eq!(
            made(&lanes),
            3 * Priority::NUM,
            "every lane's blocks at the shape"
        );
        for byte in 0..20u8 {
            put(&lanes, Priority::Data, byte);
            assert_eq!(drain(&lanes), std::vec![byte]);
        }
        assert_eq!(made(&lanes), 3 * Priority::NUM, "a burst makes no block");
    }

    /// Under `lazy` a lane makes a block the first time it wants one, and one more only while
    /// every made one is held, up to its size; a lane full of held blocks lends nothing. Turned red
    /// by a shape that makes blocks under `lazy`, by a lend that makes past the lane's size, or by a
    /// lane that lends a block of another lane.
    #[test]
    fn a_lazy_queue_makes_a_block_when_its_lane_first_wants_one_up_to_its_size() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        assert_eq!(made(&lanes), 0, "nothing at the shape");
        put(&lanes, Priority::Data, 1);
        assert_eq!(made(&lanes), 1, "the lane's first want");
        put(&lanes, Priority::Data, 2);
        assert_eq!(made(&lanes), 2, "a second while the first is held");
        assert!(
            lanes.lend(1, 0, TxLane::of(Priority::Data)).is_none(),
            "a lane of two held blocks lends nothing"
        );
        assert!(!lanes.has_room(TxLane::of(Priority::Data)));
        assert!(
            lanes.has_room(TxLane::of(Priority::Control)),
            "another lane has its own blocks"
        );
        assert_eq!(drain(&lanes), std::vec![1, 2]);
        put(&lanes, Priority::Data, 3);
        assert_eq!(made(&lanes), 2, "a block written is lent again, none made");
        assert_eq!(drain(&lanes), std::vec![3]);
    }

    /// Without QoS every priority shares the one lane of the default priority's size. Turned red
    /// by a lane per priority on a session that did not negotiate QoS (`Book::lane_of`).
    #[test]
    fn a_session_without_qos_has_one_lane() {
        let lanes = shaped(false, 2, QueueAllocation::Init);
        assert_eq!(made(&lanes), 2, "one lane of the default size");
        put(&lanes, Priority::Control, 1);
        put(&lanes, Priority::Data, 2);
        assert!(
            lanes.lend(1, 0, TxLane::of(Priority::Background)).is_none(),
            "every priority's records hold the one lane"
        );
        assert_eq!(drain(&lanes), std::vec![1, 2], "in the order lent");
    }

    /// The reader takes the highest priority whose oldest record is published, and in a lane the
    /// records in the order lent; a record still lent at a lane's front holds that lane alone.
    /// Turned red by records taken in the order lent across lanes, or by a lane held by another.
    #[test]
    fn the_highest_lane_leaves_first_and_a_lent_record_holds_its_lane_alone() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        put(&lanes, Priority::Data, 5);
        put(&lanes, Priority::Data, 6);
        put(&lanes, Priority::Control, 0);
        let open = lanes
            .lend(1, 0, TxLane::of(Priority::RealTime))
            .expect("a record of the real-time lane");
        assert_eq!(drain(&lanes), std::vec![0, 5, 6]);
        // SAFETY: the record was lent above.
        unsafe { open.base.write(1) };
        lanes
            .publish(
                open.grant.slot,
                0,
                1,
                0,
                |_, from, end, _| Some((from, end)),
                |_| 0,
            )
            .expect("published");
        assert_eq!(drain(&lanes), std::vec![1]);
    }

    /// A record the reader took part of is finished before any other starts, a higher lane's
    /// included. Turned red by a reader that picks the highest lane again after a short take
    /// (`Book::first` without `part`).
    #[test]
    fn a_record_taken_in_part_is_finished_first() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        let lent = lanes
            .lend(3, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        // SAFETY: the record was lent just now, three bytes from its base.
        unsafe { core::ptr::copy_nonoverlapping([7u8, 8, 9].as_ptr(), lent.base, 3) };
        lanes
            .publish(
                lent.grant.slot,
                0,
                3,
                0,
                |_, from, end, _| Some((from, end)),
                |_| 0,
            )
            .expect("published");
        assert_eq!(lanes.write_first(|_| 1), 1, "one byte taken");
        put(&lanes, Priority::Control, 0);
        assert_eq!(drain(&lanes), std::vec![8, 9, 0]);
    }

    /// A record whose rest a write posted from where it lies holds is the reader's next until it is
    /// taken whole: nothing of it is taken while the write stands, the same rest is handed again
    /// though a higher lane's record was published behind it, and that one leaves after. CONTROL: a
    /// write that took nothing and posted nothing leaves the record to the higher lane. Turned red
    /// by a posted write that does not hold its record (`Book::took` ignoring `stands`).
    #[test]
    fn a_record_whose_write_stands_is_the_readers_next_until_it_is_taken_whole() {
        let publish_data = |lanes: &TxLanes<Cell<bool>>| {
            let lent = lanes
                .lend(3, 0, TxLane::of(Priority::Data))
                .expect("a data record");
            // SAFETY: the record was lent just now, three bytes from its base.
            unsafe { core::ptr::copy_nonoverlapping([7u8, 8, 9].as_ptr(), lent.base, 3) };
            lanes
                .publish(
                    lent.grant.slot,
                    0,
                    3,
                    0,
                    |_, from, end, _| Some((from, end)),
                    |_| 0,
                )
                .expect("published");
        };
        let control = shaped(true, 2, QueueAllocation::Lazy);
        publish_data(&control);
        assert_eq!(control.write_first(|_| 0), 0);
        put(&control, Priority::Control, 0);
        assert_eq!(
            drain(&control),
            std::vec![0, 7, 8, 9],
            "CONTROL: a record nothing stands for gives way to a higher lane"
        );

        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        publish_data(&lanes);
        let mut posted = None;
        let taken = lanes.write_first_posted(|rest| {
            posted = Some((rest.as_ptr(), rest.len()));
            None
        });
        assert_eq!(taken, 0, "nothing is taken while the write stands");
        put(&lanes, Priority::Control, 0);
        let mut again = None;
        lanes.write_first_posted(|rest| {
            again = Some((rest.as_ptr(), rest.len()));
            None
        });
        assert_eq!(again, posted, "the same rest, where it lies");
        assert_eq!(
            lanes.write_first_posted(|rest| Some(rest.len())),
            3,
            "taken whole once the write completed"
        );
        assert_eq!(drain(&lanes), std::vec![0], "the higher lane's after it");
    }

    /// A record lent last leaves once no other is lent or published, whatever lane the others are
    /// in. Turned red by a last record taken as any loose one (`Book::first` without `last`).
    #[test]
    fn a_record_lent_last_leaves_behind_every_other() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        let open = lanes
            .lend(1, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        let close = lanes.lend(1, 0, TxLane::LAST).expect("the last record");
        // SAFETY: the record was lent just now.
        unsafe { close.base.write(0xC) };
        lanes
            .publish(
                close.grant.slot,
                0,
                1,
                0,
                |_, from, end, _| Some((from, end)),
                |_| 0,
            )
            .expect("published");
        assert!(!lanes.owes(), "the last record waits for the lent one");
        lanes.abort(open.grant.slot);
        assert_eq!(drain(&lanes), std::vec![0xC]);
        assert_eq!(
            loose_held(&lanes),
            0,
            "a loose block is let go once written"
        );
    }

    /// Before the shape each record is a block of its own, as long as it was lent, let go once
    /// written or aborted, and at most as many live as the ring's records. Turned red by a loose
    /// block kept after it is written (`Book::forget`), or by more loose records than the ring's.
    #[test]
    fn loose_records_are_blocks_of_their_own_let_go_once_written() {
        let lanes: TxLanes<Cell<bool>> = TxLanes::new(128, false).expect("the book");
        let held: Vec<TxLent> = (0..RING_RECORDS)
            .map(|_| {
                lanes
                    .lend(4, 2, TxLane::of(Priority::Data))
                    .expect("a loose record")
            })
            .collect();
        assert!(held.iter().all(|lent| lent.len == 6), "as long as lent");
        assert!(lanes.lend(4, 2, TxLane::of(Priority::Data)).is_none());
        assert_eq!(loose_held(&lanes), RING_RECORDS);
        for lent in &held {
            lanes.abort(lent.grant.slot);
        }
        assert_eq!(loose_held(&lanes), 0);
        assert_eq!(
            lanes.record_len(),
            128,
            "a loose record holds the session's batch"
        );
    }

    /// A link that opens a session writes each message of its handshake in the block made with it,
    /// which goes at the shape, at once or as the record it holds then does. Turned red by a
    /// handshake's record made as it is lent (`TxLanes::new`), by a block let go between two of them
    /// (`Book::forget`), or by one kept past the shape (`TxLanes::shape`).
    #[test]
    fn a_handshakes_records_are_written_in_the_block_made_with_the_link() {
        let lanes: TxLanes<Cell<bool>> = TxLanes::new(128, true).expect("the block");
        assert_eq!(loose_held(&lanes), 1, "made with the link");
        let lend = || {
            lanes
                .lend(128, 0, TxLane::of(Priority::Control))
                .expect("a message of the handshake")
        };
        let first = lend();
        lanes.abort(first.grant.slot);
        assert_eq!(loose_held(&lanes), 1, "kept between two messages");
        let second = lend();
        assert_eq!(second.base, first.base, "the same block");
        lanes.shape(&shape(true, 1, QueueAllocation::Lazy), Some(64));
        assert_eq!(
            loose_held(&lanes),
            1,
            "a record it holds at the shape stays"
        );
        lanes.abort(second.grant.slot);
        assert_eq!(loose_held(&lanes), 0, "and goes with the record");

        let lanes: TxLanes<Cell<bool>> = TxLanes::new(128, true).expect("the block");
        lanes.shape(&shape(true, 1, QueueAllocation::Lazy), Some(64));
        assert_eq!(loose_held(&lanes), 0, "a free one goes at the shape");
    }

    /// The record the reader takes next is handed to the writer as it is published, and what the
    /// writer leaves of it is owed first. Turned red by a publish that hands nothing over, or by
    /// one that counts a record taken in part as written (`TxLanes::publish`).
    #[test]
    fn a_record_taken_next_is_written_as_it_is_published() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        let lent = lanes
            .lend(3, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        // SAFETY: the record was lent just now, three bytes from its base.
        unsafe { core::ptr::copy_nonoverlapping([7u8, 8, 9].as_ptr(), lent.base, 3) };
        let mut handed = Vec::new();
        let through = lanes.publish(
            lent.grant.slot,
            0,
            3,
            0,
            |_, from, end, _| Some((from, end)),
            |rest| {
                handed.extend_from_slice(rest);
                2
            },
        );
        assert_eq!(handed, std::vec![7, 8, 9]);
        assert_eq!(
            through,
            Some(Through {
                published: 3,
                taken: Some(2),
                owes: true,
            })
        );
        assert_eq!(drain(&lanes), std::vec![9], "the rest alone is owed");
        let whole = lanes
            .lend(1, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        let through = lanes.publish(
            whole.grant.slot,
            0,
            1,
            0,
            |_, from, end, _| Some((from, end)),
            <[u8]>::len,
        );
        assert_eq!(
            through,
            Some(Through {
                published: 1,
                taken: Some(1),
                owes: false,
            })
        );
        assert!(!lanes.owes(), "a record taken whole is gone");
    }

    /// A record of a lane below one that waits is published and not handed to the writer, though
    /// it was lent first. Turned red by a publish that hands over the oldest record in place of
    /// the one the reader takes next (`Book::first`).
    #[test]
    fn a_record_below_a_waiting_lane_is_not_written_as_it_is_published() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        let data = lanes
            .lend(1, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        // SAFETY: the record was lent just now.
        unsafe { data.base.write(5) };
        put(&lanes, Priority::Control, 0);
        let mut handed = false;
        let through = lanes.publish(
            data.grant.slot,
            0,
            1,
            0,
            |_, from, end, _| Some((from, end)),
            |_| {
                handed = true;
                1
            },
        );
        assert!(!handed);
        assert_eq!(
            through,
            Some(Through {
                published: 1,
                taken: None,
                owes: true,
            })
        );
        assert_eq!(drain(&lanes), std::vec![0, 5]);
    }

    /// Asked to lend where they owe nothing, lanes that owe a record say so and lend nothing, a
    /// full lane lends nothing, and one with a free block lends it. Turned red by lanes that lend
    /// while a record waits (`TxLanes::lend_clear`).
    #[test]
    fn lanes_lend_clear_only_where_they_owe_nothing() {
        let lanes = shaped(true, 1, QueueAllocation::Lazy);
        let lane = TxLane::of(Priority::Data);
        put(&lanes, Priority::Data, 1);
        assert!(matches!(lanes.lend_clear(1, 0, lane), Clear::Owed));
        assert_eq!(drain(&lanes), std::vec![1]);
        assert!(matches!(lanes.lend_clear(1, 0, lane), Clear::Granted(_)));
        assert!(matches!(lanes.lend_clear(1, 0, lane), Clear::Full));
    }

    /// A KeepAlive leads only where no record of any lane is lent or published before it. Turned
    /// red by a lead read within the record's lane alone (`Book::leads`).
    #[test]
    fn a_record_leads_only_ahead_of_every_lane() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        let data = lanes
            .lend(1, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        let control = lanes
            .lend(1, 0, TxLane::of(Priority::Control))
            .expect("a control record");
        // What the seal of a record handed back is told, which it then refuses.
        let led = |slot| {
            let mut led = None;
            let refused = lanes.publish(
                slot,
                0,
                1,
                0,
                |_, _, _, leads| {
                    led = Some(leads);
                    None
                },
                |_| 0,
            );
            assert_eq!(refused, None);
            led
        };
        assert_eq!(led(control.grant.slot), Some(false));
        let control = lanes
            .lend(1, 0, TxLane::of(Priority::Control))
            .expect("a control record");
        lanes.abort(data.grant.slot);
        assert_eq!(led(control.grant.slot), Some(true));
    }

    /// The shape keeps a loose record lent before it, which leaves first. Turned red by a shape
    /// that drops or renames the loose records (`TxLanes::shape`).
    #[test]
    fn a_record_lent_before_the_shape_survives_it_and_leaves_first() {
        let lanes: TxLanes<Cell<bool>> = TxLanes::new(128, false).expect("the book");
        let before = lanes
            .lend(1, 0, TxLane::of(Priority::Data))
            .expect("a loose record");
        lanes.shape(&shape(true, 2, QueueAllocation::Init), Some(64));
        assert_eq!(lanes.record_len(), 64, "a block is the batch's frame");
        put(&lanes, Priority::Control, 0);
        // SAFETY: the record was lent above, before the shape, and its bytes stayed where they are.
        unsafe { before.base.write(9) };
        lanes
            .publish(
                before.grant.slot,
                0,
                1,
                0,
                |_, from, end, _| Some((from, end)),
                |_| 0,
            )
            .expect("published");
        assert_eq!(drain(&lanes), std::vec![9, 0]);
    }

    /// A control record behind a fence leaves after every record published before the fence, which
    /// keep the lanes' order among themselves, and ahead of every record published after it,
    /// however high its lane. Turned red by a control lane taken first all the same
    /// (`Book::waiting` not asked by `Book::first`), or by a fence that holds the control lane
    /// alone, whose RealTime record leaves ahead of the control one.
    #[test]
    fn a_fenced_control_record_leaves_between_what_was_published_before_and_after() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        put(&lanes, Priority::Background, 7);
        put(&lanes, Priority::Data, 5);
        lanes.fence();
        put(&lanes, Priority::Control, 0);
        put(&lanes, Priority::RealTime, 1);
        assert_eq!(drain(&lanes), std::vec![5, 7, 0, 1]);
    }

    /// Control records and data fenced in turn leave in the order they were published in: the
    /// fence of a later control record holds back no earlier one, whose declaration the data
    /// between them is sent on. Turned red by a fence that holds the whole control lane.
    #[test]
    fn control_records_and_data_fenced_in_turn_leave_in_their_order() {
        let lanes = shaped(true, 3, QueueAllocation::Lazy);
        for (at, priority) in [
            Priority::Control,
            Priority::Data,
            Priority::Control,
            Priority::RealTime,
            Priority::Control,
        ]
        .into_iter()
        .enumerate()
        {
            if priority == Priority::Control {
                lanes.fence();
            }
            put(&lanes, priority, u8::try_from(at).expect("five records"));
        }
        assert_eq!(drain(&lanes), std::vec![0, 1, 2, 3, 4]);
    }

    /// A fence is owed what was published before it and nothing later: raised over lanes that hold
    /// none but control records it holds nothing, and once what it is owed has left a control
    /// record passes the data published after the fence. Turned red by a fence kept past what it
    /// is owed (`Book::forget`), or raised over nothing (`TxLanes::fence`).
    #[test]
    fn a_fence_holds_nothing_once_what_it_is_owed_has_left() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        put(&lanes, Priority::Control, 0);
        lanes.fence();
        assert_eq!(lanes.with_book(|book| book.fence), 0, "nothing is owed");
        put(&lanes, Priority::Data, 5);
        assert_eq!(drain(&lanes), std::vec![0, 5]);

        put(&lanes, Priority::Data, 6);
        lanes.fence();
        assert_ne!(lanes.with_book(|book| book.fence), 0, "CONTROL: held");
        assert_eq!(drain(&lanes), std::vec![6]);
        assert_eq!(lanes.with_book(|book| book.fence), 0, "passed");
        put(&lanes, Priority::Background, 7);
        put(&lanes, Priority::Control, 0);
        assert_eq!(drain(&lanes), std::vec![0, 7]);
    }

    /// A record lent before the fence and published after it, at the front of a lane that owes the
    /// fence a record behind it, leaves with that record and ahead of the control one: neither the
    /// lane nor the control lane is left waiting for the other. Turned red by a lane read by its
    /// front alone (`Book::waiting`), where nothing leaves again.
    #[test]
    fn a_record_lent_before_the_fence_leaves_with_what_the_fence_is_owed_behind_it() {
        let lanes = shaped(true, 2, QueueAllocation::Lazy);
        let open = lanes
            .lend(1, 0, TxLane::of(Priority::Data))
            .expect("a data record");
        put(&lanes, Priority::Data, 6);
        lanes.fence();
        put(&lanes, Priority::Control, 0);
        assert!(drain(&lanes).is_empty(), "the lane's front is still lent");
        // SAFETY: the record was lent above.
        unsafe { open.base.write(5) };
        lanes
            .publish(
                open.grant.slot,
                0,
                1,
                0,
                |_, from, end, _| Some((from, end)),
                |_| 0,
            )
            .expect("published");
        assert_eq!(drain(&lanes), std::vec![5, 6, 0]);
    }

    /// Lanes shaped into one leave in the order lent, whatever the priorities, fenced or not.
    /// Turned red by a fence over one lane that reads it as the control one (`TxLanes::fence`).
    #[test]
    fn a_fence_over_one_lane_keeps_its_order() {
        let lanes = shaped(false, 3, QueueAllocation::Lazy);
        put(&lanes, Priority::Data, 5);
        lanes.fence();
        put(&lanes, Priority::Control, 0);
        put(&lanes, Priority::RealTime, 1);
        assert_eq!(drain(&lanes), std::vec![5, 0, 1]);
    }

    /// A record lent before the shape, the handshake's last step, leaves ahead of the data a fence
    /// raised after it is owed. Turned red by a fence that counts the loose records with the lanes
    /// (`Book::waiting`).
    #[test]
    fn a_fence_does_not_hold_what_was_lent_before_the_shape() {
        let lanes: TxLanes<Cell<bool>> = TxLanes::new(128, false).expect("the book");
        put(&lanes, Priority::Control, 9);
        lanes.shape(&shape(true, 2, QueueAllocation::Lazy), Some(64));
        put(&lanes, Priority::Data, 5);
        lanes.fence();
        put(&lanes, Priority::Control, 0);
        assert_eq!(drain(&lanes), std::vec![9, 5, 0]);
    }
}
