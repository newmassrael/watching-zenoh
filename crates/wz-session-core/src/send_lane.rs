// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The send lanes of one session (`docs/design/link-send-lane.md`): what waits to leave for each link or
//! group, in the order it was laid. A lane is a list of chunks of one store, taken once as the session
//! opens. A message is laid as a RECORD that lies whole in one chunk, with no sequence number: a word,
//! a head its layer and its writer keep, and its bytes, in front of which its layer leaves the room its
//! frame's head will take.
//!
//! Two ends work on a lane.
//!
//! - **Laying** goes under the session's one hold ([`LayEnd`]), so messages of two threads lie in one
//!   order in every lane. It gives a record its place and is done; the bytes are written outside the
//!   hold and the record then filled ([`Laid::fill`]). It calls no link and waits for nothing.
//! - **Writing** is the turn of one thread at a time ([`Writer`]). The word that gives the turn counts who
//!   asks for it: the first has it, and one that finds it taken leaves its count there and goes, having
//!   nothing to wait for. A writer gives the turn back only where nobody was counted since it last looked,
//!   and looks again otherwise, so no record is left with nobody to write it.
//!
//! Neither end holds the other out. A record's word is written last and read first, so the writer comes to
//! no bytes before they stand; it stops at a record that is not filled, and who fills it asks for the turn.
//! How far it came ([`LaneRow`]) is what a layer reads to know what is free again.
//!
//! A lane that is written out goes back to the front of its chunk, so a link that takes what it is handed
//! uses the same few lines of memory again and again, and the store's other pages are never touched. That
//! moves both ends at once, so it is done under the hold and in the writer's turn together, which costs
//! nothing: a put that finds its lane empty takes the turn anyway, to write.
//!
//! A chunk the writer has passed goes back on a word of the store, one exchange each, and who lays gathers
//! them all by one more, so no chunk is taken off a list another thread is moving. Each lane has a floor of
//! chunks of its own and borrows past it by the rule of [`crate::lent_share`].

use core::marker::PhantomData;
use core::mem::size_of;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::lent_share::{Borrows, Pool};
use crate::runtime_cell::{AtomicWord, WordCell};

/// The bytes a word takes, by which every place of a store is counted.
const UNIT: usize = size_of::<u64>();

/// A word a store may hold in its bytes.
///
/// # Safety
///
/// The type has the size and the alignment of a `u64` or a smaller alignment, every bit pattern of those
/// bytes is a value of it, and it holds nothing a drop would give back.
pub unsafe trait LaneWord: WordCell {}

// SAFETY: the target's atomic word is `repr(transparent)` over the core's or over a cell of a `u64`.
unsafe impl LaneWord for AtomicWord {}
// SAFETY: a cell has the layout of what it holds.
unsafe impl LaneWord for core::cell::Cell<u64> {}
// SAFETY: the model checker's word is the core's in a wrapper of its layout.
#[cfg(all(feature = "model", any(unix, windows)))]
unsafe impl LaneWord for wz_host_sync::atomic::AtomicU64 {}

/// What a record keeps beside its bytes.
///
/// # Safety
///
/// The type has no padding, so a record's place holds written bytes alone whatever head lay there.
pub unsafe trait LaneHead: Copy {}

// SAFETY: a sequence of words has no byte that is not a word's.
unsafe impl<const N: usize> LaneHead for [u64; N] {}
// SAFETY: every byte of it is its value's.
unsafe impl LaneHead for u32 {}

/// What a record's word says. A word of zeroes is of a place nothing is filled at yet: the writer goes no
/// further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    /// Nothing yet.
    Open,
    /// A record of `units` that holds `len` bytes.
    Record { units: u32, len: u32 },
    /// A record of `units` its layer gave up.
    Void { units: u32 },
    /// The lane goes on at a place of this or another chunk.
    Goes { to: u32 },
}

impl Says {
    const KIND: u64 = 3;
    const RECORD: u64 = 1;
    const VOID: u64 = 2;
    const GOES: u64 = 3;
    /// The most units a record takes, what its bits of the word hold.
    const UNITS_MOST: u32 = (1 << 30) - 1;

    fn word(self) -> u64 {
        match self {
            Self::Open => 0,
            Self::Record { units, len } => {
                Self::RECORD | (u64::from(units) << 2) | (u64::from(len) << 32)
            }
            Self::Void { units } => Self::VOID | (u64::from(units) << 2),
            Self::Goes { to } => Self::GOES | (u64::from(to) << 32),
        }
    }

    fn of(word: u64) -> Self {
        let units = (word as u32) >> 2;
        let high = (word >> 32) as u32;
        match word & Self::KIND {
            Self::RECORD => Self::Record { units, len: high },
            Self::VOID => Self::Void { units },
            Self::GOES => Self::Goes { to: high },
            _ => Self::Open,
        }
    }
}

/// The words of a lane both ends reach.
#[derive(Debug)]
pub struct LaneRow<W> {
    /// Who asked for the writer's turn since it was last given back: none, and nobody has it.
    turn: W,
    /// The place the writer comes to next: everything before it is free. [`Self::CLOSED`] for a lane that
    /// is not open.
    head: W,
}

impl<W: WordCell> LaneRow<W> {
    const CLOSED: u64 = u64::MAX;

    /// The row of a lane that is not open.
    pub fn new() -> Self {
        Self {
            turn: W::new(0),
            head: W::new(Self::CLOSED),
        }
    }
}

impl<W: WordCell> Default for LaneRow<W> {
    fn default() -> Self {
        Self::new()
    }
}

/// What the laying end keeps of a lane.
#[derive(Clone, Copy, Debug, Default)]
pub struct LaneTail {
    /// Where the next record goes.
    at: u32,
    /// Where the chunk it lies in starts.
    start: u32,
    /// The chunks the lane holds, those its writer passed and nobody gathered included.
    held: u32,
}

/// How a store is divided.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// The bytes of a chunk. A record takes less than one.
    pub chunk: usize,
    /// The chunks that are each lane's own.
    pub floor: u32,
    /// How much a lane may borrow of what is no lane's own.
    pub borrows: Borrows,
}

/// Why a record was given no place. Nothing was laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The lane is not open.
    Closed,
    /// No chunk is long enough for it.
    Long,
    /// The lane has no room: what it waits for is its writer.
    Full,
    /// All that was laid is written, and its writer is about to give the turn back: ask again.
    Leaving,
}

/// The lanes of a session: its store of chunks and the row of each lane. `H` is what a record keeps
/// beside its bytes.
#[derive(Debug)]
pub struct Lanes<'a, W, H> {
    base: NonNull<u8>,
    /// The units of a chunk.
    chunk: u32,
    rows: &'a [LaneRow<W>],
    /// The chunks given back and not gathered: one more than the last one's number, none at zero. Each
    /// names the one given back before it in its first word, and the lane that held it.
    back: W,
    store: PhantomData<(&'a mut [u8], H)>,
}

// SAFETY: a record's bytes are its layer's alone until its word is filled with release order, and its
// writer's alone from its read of that word, with acquire order, until its row says that it has passed
// them; one thread has the turn at a time, by the exchange that gives it. A layer reaches a place again only
// after it read that row with acquire order, or gathered its chunk by an exchange that orders it after the
// writer's. So no two threads reach the same bytes, the heads that lie there go from one thread to another,
// and a word that no two threads may share keeps the lanes from being shared.
unsafe impl<W: Sync, H: Send> Sync for Lanes<'_, W, H> {}
// SAFETY: as above; the store is borrowed for the lanes alone.
unsafe impl<W: Sync + Send, H: Send> Send for Lanes<'_, W, H> {}

/// The laying end of every lane of a session, kept under the session's one hold.
#[derive(Debug)]
pub struct LayEnd<'a> {
    /// The address of the store it lays in.
    of: usize,
    tails: &'a mut [LaneTail],
    /// The chunks no lane holds, as the lanes' `back` names them.
    free: u32,
    floor: u32,
    pool: Pool,
}

impl<'a, W: LaneWord, H: LaneHead> Lanes<'a, W, H> {
    /// The units of a record before its bytes.
    const BEFORE: usize = 1 + size_of::<H>().div_ceil(UNIT);

    /// The lanes of `rows` over `bytes`, none of them open, and their laying end over `tails`, a tail to
    /// each. None where the store does not hold every lane's floor, or a chunk no byte.
    pub fn over(
        bytes: &'a mut [u8],
        shape: Shape,
        rows: &'a mut [LaneRow<W>],
        tails: &'a mut [LaneTail],
    ) -> Option<(Self, LayEnd<'a>)> {
        const {
            assert!(
                size_of::<W>() == UNIT && align_of::<W>() <= UNIT && align_of::<H>() <= UNIT,
                "a word and a head lie at a unit"
            );
        }
        let bytes = bytes.get_mut(bytes.as_ptr().align_offset(UNIT)..)?;
        let chunk = u32::try_from(shape.chunk / UNIT).ok()?;
        let floors = u32::try_from(rows.len()).ok()?.checked_mul(shape.floor)?;
        let units = u32::try_from(bytes.len() / UNIT).ok()?;
        let chunks = units.checked_div(chunk)?;
        let lent = chunks.checked_sub(floors)?;
        if shape.floor == 0
            || tails.len() != rows.len()
            || chunk > Says::UNITS_MOST
            || Self::units(1).is_none_or(|least| least >= chunk)
        {
            return None;
        }
        let lanes = Self {
            base: NonNull::from(bytes).cast(),
            chunk,
            rows,
            back: W::new(0),
            store: PhantomData,
        };
        for number in 1..=chunks {
            let next = if number == chunks {
                0
            } else {
                number.saturating_add(1)
            };
            lanes
                .word(lanes.chunk_at(number))
                .store(u64::from(next), Ordering::Relaxed);
        }
        tails.fill(LaneTail::default());
        let lay = LayEnd {
            of: lanes.address(),
            tails,
            free: chunks.min(1),
            floor: shape.floor,
            pool: Pool::new(lent, shape.borrows),
        };
        Some((lanes, lay))
    }

    fn address(&self) -> usize {
        self.base.as_ptr() as usize
    }

    /// The units a record of `room` bytes takes.
    fn units(room: usize) -> Option<u32> {
        u32::try_from(Self::BEFORE.checked_add(room.div_ceil(UNIT))?).ok()
    }

    /// Where the chunk of `number` starts, the first being one.
    fn chunk_at(&self, number: u32) -> u32 {
        number.saturating_sub(1).saturating_mul(self.chunk)
    }

    /// The byte `units` past the place `at`.
    fn byte(&self, at: u32, units: usize) -> *mut u8 {
        let byte = (at as usize).saturating_add(units).saturating_mul(UNIT);
        self.base.as_ptr().wrapping_add(byte)
    }

    /// The word at `at`.
    fn word(&self, at: u32) -> &W {
        // SAFETY: every place this module makes is a unit of a chunk of the store, which is borrowed for as
        // long as the lanes stand; any bits there are a word (`LaneWord`), and a place that holds a word is
        // reached as nothing else while a thread may read it.
        unsafe { &*self.byte(at, 0).cast::<W>() }
    }

    /// Ask for the writer's turn of `lane`: none where another has it, who then looks at the lane once more
    /// before it goes, and where the lane is not open.
    pub fn enter(&self, lane: usize) -> Option<Writer<'_, W, H>> {
        let row = self.rows.get(lane)?;
        // The release orders what was filled before the writer that finds the count.
        if row.turn.fetch_add(1, Ordering::AcqRel) != 0 {
            return None;
        }
        self.has_turn(lane)
    }

    /// The writer of `lane`, whose turn the caller has just taken.
    fn has_turn(&self, lane: usize) -> Option<Writer<'_, W, H>> {
        let row = self.rows.get(lane)?;
        let mut seen = 1;
        loop {
            let head = row.head.load(Ordering::Acquire);
            if head != LaneRow::<W>::CLOSED {
                return Some(Writer {
                    lanes: self,
                    row,
                    lane,
                    seen,
                    at: head as u32,
                });
            }
            // One that asked meanwhile may have laid in a lane opened since: its record is this one's.
            match row
                .turn
                .compare_exchange(seen, 0, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return None,
                Err(now) => seen = now,
            }
        }
    }

    /// The chunk that starts at `start`, of `lane`, is free.
    fn give_back(&self, start: u32, lane: usize) {
        let number = start.checked_div(self.chunk).unwrap_or(0).saturating_add(1);
        let first = self.word(start);
        let mut last = self.back.load(Ordering::Relaxed);
        loop {
            first.store(
                (last as u32 as u64) | ((lane as u64) << 32),
                Ordering::Relaxed,
            );
            match self.back.compare_exchange(
                last,
                u64::from(number),
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => return,
                Err(now) => last = now,
            }
        }
    }
}

impl LayEnd<'_> {
    /// Open `lane` with a chunk of its floor. False where it is open, and for no lane of these.
    #[must_use = "a lane that did not open takes nothing"]
    pub fn open<W: LaneWord, H: LaneHead>(&mut self, lanes: &Lanes<'_, W, H>, lane: usize) -> bool {
        let Some(row) = lanes.rows.get(lane).filter(|_| self.of == lanes.address()) else {
            return false;
        };
        if self.is_open(lane) {
            return false;
        }
        let Some(start) = self.take(lanes, lane) else {
            return false;
        };
        lanes
            .word(start)
            .store(Says::Open.word(), Ordering::Relaxed);
        self.stands(lane, start, start);
        row.head.store(u64::from(start), Ordering::Release);
        true
    }

    /// Whether `lane` is open.
    pub fn is_open(&self, lane: usize) -> bool {
        self.tails.get(lane).is_some_and(|tail| tail.held != 0)
    }

    /// The next record of `lane` goes at `at`, in the chunk that starts at `start`.
    fn stands(&mut self, lane: usize, at: u32, start: u32) {
        if let Some(tail) = self.tails.get_mut(lane) {
            tail.at = at;
            tail.start = start;
        }
    }

    /// Lay a record of up to `room` bytes behind what `lane` holds. The caller writes its bytes with the
    /// hold let go, and then fills it.
    pub fn lay<'l, W: LaneWord, H: LaneHead>(
        &mut self,
        lanes: &'l Lanes<'_, W, H>,
        lane: usize,
        room: usize,
    ) -> Result<Laid<'l, W, H>, Refused> {
        let (Some(row), Some(&tail)) = (lanes.rows.get(lane), self.tails.get(lane)) else {
            return Err(Refused::Closed);
        };
        if tail.held == 0 || self.of != lanes.address() {
            return Err(Refused::Closed);
        }
        let units = Lanes::<W, H>::units(room)
            .filter(|units| *units < lanes.chunk)
            .ok_or(Refused::Long)?;
        let LaneTail { mut at, start, .. } = tail;
        let mut head = row.head.load(Ordering::Acquire) as u32;
        let mut turn = false;
        if head == at && at != start {
            // Written out: back to the front, in the turn the caller asks for next anyway.
            turn = row
                .turn
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
                .is_ok();
            if turn {
                lanes
                    .word(start)
                    .store(Says::Open.word(), Ordering::Relaxed);
                row.head.store(u64::from(start), Ordering::Relaxed);
                (at, head) = (start, start);
            }
        }
        // The word behind the record lies in its chunk, and before what the writer has still to read.
        let ends = |from: u32| from.saturating_add(units);
        let here = head.wrapping_sub(start) < lanes.chunk;
        let limit = if here && head > at {
            head
        } else {
            start.saturating_add(lanes.chunk)
        };
        let (to, start) = if ends(at) < limit {
            (at, start)
        } else if here && head <= at && ends(start) < head {
            (start, start)
        } else {
            match self.take(lanes, lane) {
                Some(other) => (other, other),
                None if head == at => return Err(Refused::Leaving),
                None => return Err(Refused::Full),
            }
        };
        lanes
            .word(ends(to))
            .store(Says::Open.word(), Ordering::Relaxed);
        if to != at {
            lanes.word(to).store(Says::Open.word(), Ordering::Relaxed);
            lanes
                .word(at)
                .store(Says::Goes { to }.word(), Ordering::Release);
        }
        self.stands(lane, ends(to), start);
        Ok(Laid {
            lanes,
            lane,
            at: to,
            units,
            room,
            turn,
        })
    }

    /// A chunk for `lane`, as far as its share goes: where it starts.
    fn take<W: LaneWord, H: LaneHead>(
        &mut self,
        lanes: &Lanes<'_, W, H>,
        lane: usize,
    ) -> Option<u32> {
        if let Some(start) = self.grant(lanes, lane) {
            return Some(start);
        }
        self.gather(lanes);
        self.grant(lanes, lane)
    }

    fn grant<W: LaneWord, H: LaneHead>(
        &mut self,
        lanes: &Lanes<'_, W, H>,
        lane: usize,
    ) -> Option<u32> {
        let tail = self.tails.get_mut(lane)?;
        let borrowed = tail.held.saturating_sub(self.floor);
        let held = tail.held.saturating_add(1);
        if self.free == 0 || held > self.pool.most(self.floor, borrowed) {
            return None;
        }
        let start = lanes.chunk_at(self.free);
        self.free = lanes.word(start).load(Ordering::Relaxed) as u32;
        tail.held = held;
        self.pool.moves(borrowed, held.saturating_sub(self.floor));
        Some(start)
    }

    /// Take in every chunk the writers gave back.
    fn gather<W: LaneWord, H: LaneHead>(&mut self, lanes: &Lanes<'_, W, H>) {
        // Taken all at once, so none is taken off a list another thread is moving.
        let mut number = lanes.back.fetch_and(0, Ordering::Acquire) as u32;
        while number != 0 {
            let first = lanes.word(lanes.chunk_at(number));
            let said = first.load(Ordering::Relaxed);
            first.store(u64::from(self.free), Ordering::Relaxed);
            self.free = number;
            if let Some(tail) = self.tails.get_mut((said >> 32) as usize) {
                let borrowed = tail.held.saturating_sub(self.floor);
                tail.held = tail.held.saturating_sub(1);
                self.pool
                    .moves(borrowed, tail.held.saturating_sub(self.floor));
            }
            number = said as u32;
        }
    }

    /// Close `lane`, handing `left` each record it still holds, and give its chunks back. False, the lane
    /// open as it was but for the records handed over, where a writer has the turn or a layer has not
    /// filled its record: ask again once they are gone.
    #[must_use = "a lane that did not close is still held"]
    pub fn close<W: LaneWord, H: LaneHead>(
        &mut self,
        lanes: &Lanes<'_, W, H>,
        lane: usize,
        left: &mut dyn FnMut(Record<'_, H>),
    ) -> bool {
        let (Some(row), Some(&tail)) = (lanes.rows.get(lane), self.tails.get(lane)) else {
            return false;
        };
        if tail.held == 0
            || self.of != lanes.address()
            || row
                .turn
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
        {
            return false;
        }
        let Some(mut writer) = lanes.has_turn(lane) else {
            return false;
        };
        while let Some(record) = writer.first() {
            left(record);
            writer.passes();
        }
        if writer.at != tail.at {
            writer.hands_over();
            return false;
        }
        row.head.store(LaneRow::<W>::CLOSED, Ordering::Relaxed);
        row.turn.store(0, Ordering::Release);
        lanes.give_back(tail.start, lane);
        self.gather(lanes);
        true
    }
}

/// A place in a lane, its layer's alone until it is filled. The writer goes no further than it, so it is
/// always filled or given up.
#[derive(Debug)]
#[must_use = "a lane goes no further than a record that is neither filled nor given up"]
pub struct Laid<'l, W, H> {
    lanes: &'l Lanes<'l, W, H>,
    lane: usize,
    at: u32,
    units: u32,
    room: usize,
    /// Whether the layer took the writer's turn as it laid it.
    turn: bool,
}

impl<'l, W: LaneWord, H: LaneHead> Laid<'l, W, H> {
    /// The record's bytes, as many as it was laid for.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        let from = self.lanes.byte(self.at, Lanes::<W, H>::BEFORE);
        // SAFETY: the bytes lie in the record, whose units hold them, inside one chunk of the store; they are
        // its layer's alone until it is filled, which takes this value, and were written before: the store
        // was handed over as bytes.
        unsafe { core::slice::from_raw_parts_mut(from, self.room) }
    }

    /// The record holds the first `len` of its bytes, and `head`. The turn to write the lane where nobody has
    /// it: who is handed it writes, and one that is not has nothing left to do.
    #[must_use = "a turn that is not given back keeps the lane from being written"]
    pub fn fill(self, head: H, len: usize) -> Option<Writer<'l, W, H>> {
        let at = self.lanes.byte(self.at, 1).cast::<H>();
        // SAFETY: the head's units lie behind the record's word, aligned for it (`Lanes::over`), and are its
        // layer's alone until the word is filled.
        unsafe { at.write(head) };
        let len = len.min(self.room) as u32;
        let units = self.units;
        self.publish(Says::Record { units, len })
    }

    /// The record is given up: the writer passes it. The turn as [`Self::fill`] says.
    #[must_use = "a turn that is not given back keeps the lane from being written"]
    pub fn void(self) -> Option<Writer<'l, W, H>> {
        let units = self.units;
        self.publish(Says::Void { units })
    }

    fn publish(self, says: Says) -> Option<Writer<'l, W, H>> {
        self.lanes
            .word(self.at)
            .store(says.word(), Ordering::Release);
        if self.turn {
            self.lanes.has_turn(self.lane)
        } else {
            self.lanes.enter(self.lane)
        }
    }
}

/// A record as its writer finds it.
#[derive(Debug)]
pub struct Record<'r, H> {
    /// What the layer said of it, and the writer keeps of it from one look to the next.
    pub head: &'r mut H,
    /// Its bytes. The writer may write in them: what is sent makes room for the head of what follows.
    pub bytes: &'r mut [u8],
}

/// The writer's turn of a lane.
#[derive(Debug)]
#[must_use = "a turn that is not given back keeps the lane from being written"]
pub struct Writer<'l, W, H> {
    lanes: &'l Lanes<'l, W, H>,
    row: &'l LaneRow<W>,
    lane: usize,
    /// How many had asked for the turn as the lane was last looked at.
    seen: u64,
    /// The place it comes to next.
    at: u32,
}

impl<W: LaneWord, H: LaneHead> Writer<'_, W, H> {
    /// The lane it writes.
    pub fn lane(&self) -> usize {
        self.lane
    }

    /// The first record that waits, the same one until it is passed. None where none is filled.
    pub fn first(&mut self) -> Option<Record<'_, H>> {
        loop {
            match Says::of(self.lanes.word(self.at).load(Ordering::Acquire)) {
                Says::Open => return None,
                Says::Void { units } => self.stands(self.at.saturating_add(units)),
                Says::Goes { to } => self.goes(to),
                Says::Record { len, .. } => {
                    let head = self.lanes.byte(self.at, 1).cast::<H>();
                    let bytes = self.lanes.byte(self.at, Lanes::<W, H>::BEFORE);
                    // SAFETY: the record is filled, so its head and `len` bytes were written, no layer
                    // reaches them until the row says they are passed, and this turn is the one writer's; the
                    // borrow of the writer keeps a second look from living beside this one.
                    return Some(unsafe {
                        Record {
                            head: &mut *head,
                            bytes: core::slice::from_raw_parts_mut(bytes, len as usize),
                        }
                    });
                }
            }
        }
    }

    /// The first record is done with, written or dropped: its bytes are free.
    pub fn passes(&mut self) {
        if let Says::Record { units, .. } =
            Says::of(self.lanes.word(self.at).load(Ordering::Relaxed))
        {
            self.stands(self.at.saturating_add(units));
        }
    }

    /// The writer stands at `at`, and reads nothing before it any more.
    fn stands(&mut self, at: u32) {
        self.at = at;
        self.row.head.store(u64::from(at), Ordering::Release);
    }

    /// The lane goes on at `to`: the chunk it leaves is given back, once the row says that it is left.
    fn goes(&mut self, to: u32) {
        let start = |at: u32| at.saturating_sub(at.checked_rem(self.lanes.chunk).unwrap_or(0));
        let (left, other) = (start(self.at), start(to));
        self.stands(to);
        if left != other {
            self.lanes.give_back(left, self.lane);
        }
    }

    /// Give the turn back. The writer again, to look at the lane once more, where another asked for the turn
    /// since it last looked: that one left its record to this writer.
    pub fn leaves(mut self) -> Option<Self> {
        match self
            .row
            .turn
            .compare_exchange(self.seen, 0, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => None,
            Err(now) => {
                self.seen = now;
                Some(self)
            }
        }
    }

    /// Give the turn back with records left, whoever asked for it meanwhile. The caller then wakes who goes
    /// on, and not before: one woken while the turn is held leaves its count and goes, and a writer that
    /// looked again for that count would never go.
    pub fn hands_over(self) {
        self.row.turn.store(0, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::vec;
    use std::vec::Vec;

    type Local<'a> = Lanes<'a, Cell<u64>, u32>;

    /// The bytes of a chunk: two records of eight bytes and the word behind them.
    const CHUNK: usize = 64;
    const ONE: Borrows = match Borrows::times(0) {
        Some(one) => one,
        None => Borrows::NONE,
    };

    /// Run `scene` over a store of `chunks`, whose `lanes` have a floor of `floor`, all of them open.
    fn over(
        chunks: usize,
        lanes: usize,
        floor: u32,
        scene: impl FnOnce(&Local<'_>, &mut LayEnd<'_>),
    ) {
        let mut bytes = vec![0xa5; chunks * CHUNK + UNIT - 1];
        let mut rows: Vec<LaneRow<Cell<u64>>> = (0..lanes).map(|_| LaneRow::new()).collect();
        let mut tails = vec![LaneTail::default(); lanes];
        let shape = Shape {
            chunk: CHUNK,
            floor,
            borrows: ONE,
        };
        let (store, mut lay) =
            Lanes::over(&mut bytes, shape, &mut rows, &mut tails).expect("the floors fit");
        for lane in 0..lanes {
            assert!(lay.open(&store, lane));
        }
        scene(&store, &mut lay);
    }

    /// Fill `laid` with `n`, in its head and its eight bytes.
    fn fill<'l, W: LaneWord>(mut laid: Laid<'l, W, u32>, n: u32) -> Option<Writer<'l, W, u32>> {
        laid.bytes_mut().fill(n as u8);
        laid.fill(n, 8)
    }

    /// Put `n` in `lane`: the turn it is handed.
    fn put<'l>(
        lay: &mut LayEnd<'_>,
        lanes: &'l Local<'_>,
        lane: usize,
        n: u32,
    ) -> Option<Writer<'l, Cell<u64>, u32>> {
        fill(lay.lay(lanes, lane, 8).expect("room"), n)
    }

    /// Write all the writer comes to, and leave: what it wrote.
    fn write<W: LaneWord>(writer: Option<Writer<'_, W, u32>>) -> Vec<u32> {
        let mut wrote = Vec::new();
        write_to(writer, &mut |n| wrote.push(n));
        wrote
    }

    /// [`write`], each record told to `wire` in the turn that writes it.
    fn write_to<W: LaneWord>(writer: Option<Writer<'_, W, u32>>, wire: &mut dyn FnMut(u32)) {
        let mut turn = writer;
        while let Some(mut writer) = turn {
            while let Some(record) = writer.first() {
                assert_eq!(record.bytes, [*record.head as u8; 8], "whole, and its own");
                wire(*record.head);
                writer.passes();
            }
            turn = writer.leaves();
        }
    }

    /// Hand the turn on with the records left where they are.
    fn leave(writer: Option<Writer<'_, Cell<u64>, u32>>) {
        writer.expect("the turn").hands_over();
    }

    /// Each word says what it was written to say, at its widest too. Turned red by fields that overlap.
    #[test]
    fn a_word_says_what_it_was_written_to_say() {
        let most = Says::UNITS_MOST;
        for says in [
            Says::Open,
            Says::Record { units: 3, len: 0 },
            Says::Record {
                units: most,
                len: u32::MAX,
            },
            Says::Void { units: most },
            Says::Goes { to: 0 },
            Says::Goes { to: u32::MAX },
        ] {
            assert_eq!(Says::of(says.word()), says);
        }
        assert_eq!(Says::Open.word(), 0);
    }

    /// A lane written out at each put uses the front of one chunk alone. Turned red by a lane that goes on
    /// behind what it wrote.
    #[test]
    fn a_lane_written_out_goes_back_to_the_front_of_its_chunk() {
        over(3, 1, 1, |lanes, lay| {
            for n in 0..9 {
                let mut laid = lay.lay(lanes, 0, 8).expect("room");
                let at = laid.bytes_mut().as_ptr() as usize - lanes.address();
                assert_eq!(at, 2 * UNIT, "put {n}");
                assert_eq!(write(fill(laid, n)), [n]);
            }
            assert_eq!(lay.tails[0].held, 1);
        });
    }

    /// What waits is written in the order it was laid, across the end of a chunk and around one, and every
    /// chunk but the last comes back. Turned red by a place a record waits at given again, or a chunk lost.
    #[test]
    fn what_waits_is_written_in_the_order_it_was_laid() {
        over(3, 1, 3, |lanes, lay| {
            for round in 0..5 {
                for n in 0..6 {
                    leave(put(lay, lanes, 0, n));
                }
                assert_eq!(lay.lay(lanes, 0, 8).err(), Some(Refused::Full));
                assert_eq!(write(lanes.enter(0)), [0, 1, 2, 3, 4, 5], "round {round}");
                lay.gather(lanes);
                assert_eq!(lay.tails[0].held, 1);
            }
        });
    }

    /// A lane of one chunk goes around it: the place a record left is laid at again while the next waits.
    #[test]
    fn a_lane_of_one_chunk_goes_around_it() {
        over(1, 1, 1, |lanes, lay| {
            leave(put(lay, lanes, 0, 0));
            leave(put(lay, lanes, 0, 1));
            for n in 2..20 {
                assert_eq!(lay.lay(lanes, 0, 8).err(), Some(Refused::Full));
                let mut writer = lanes.enter(0).expect("the turn");
                assert_eq!(writer.first().map(|record| *record.head), Some(n - 2));
                writer.passes();
                writer.hands_over();
                // The word behind the new record is the first one's place, still to be read by nobody.
                let laid = lay.lay(lanes, 0, 0).expect("one unit less");
                assert!(laid.void().map(Writer::hands_over).is_some());
                let mut writer = lanes.enter(0).expect("the turn");
                assert_eq!(writer.first().map(|record| *record.head), Some(n - 1));
                writer.passes();
                assert!(writer.first().is_none(), "the one given up is passed");
                writer.hands_over();
                leave(put(lay, lanes, 0, n - 1));
                leave(put(lay, lanes, 0, n));
            }
        });
    }

    /// The writer goes no further than a record that is not filled, and who fills it writes what was filled
    /// behind it. Turned red by a record behind another written first.
    #[test]
    fn a_record_not_filled_holds_what_lies_behind_it() {
        over(2, 1, 2, |lanes, lay| {
            let first = lay.lay(lanes, 0, 8).expect("room");
            let second = lay.lay(lanes, 0, 8).expect("room");
            assert_eq!(write(fill(second, 2)), [0u32; 0]);
            assert_eq!(write(fill(first, 1)), [1, 2]);
        });
    }

    /// A put that finds the turn taken leaves its record to the writer, which finds it before it goes.
    /// Turned red by a writer that goes without looking again.
    #[test]
    fn who_finds_the_turn_taken_leaves_its_record_to_the_writer() {
        over(2, 1, 2, |lanes, lay| {
            let mut writer = put(lay, lanes, 0, 1).expect("the turn");
            assert_eq!(writer.first().map(|record| *record.head), Some(1));
            writer.passes();
            assert!(writer.first().is_none());
            assert!(put(lay, lanes, 0, 2).is_none());
            let again = writer.leaves();
            assert!(again.is_some());
            assert_eq!(write(again), [2]);
        });
    }

    /// A record given up is passed, and one laid in the turn it took along gives that turn back.
    #[test]
    fn a_record_given_up_is_passed() {
        over(2, 1, 2, |lanes, lay| {
            assert_eq!(write(put(lay, lanes, 0, 1)), [1]);
            let given_up = lay.lay(lanes, 0, 8).expect("room");
            assert!(lanes.enter(0).is_none(), "laid in the writer's turn");
            assert_eq!(write(given_up.void()), [0u32; 0]);
            assert_eq!(write(put(lay, lanes, 0, 2)), [2]);
        });
    }

    /// What no chunk holds is refused as such, and a lane that is not open takes nothing and has no turn.
    #[test]
    fn what_a_lane_never_takes_is_refused_by_name() {
        over(2, 1, 1, |lanes, lay| {
            assert_eq!(lay.lay(lanes, 0, 41).err(), Some(Refused::Long));
            assert!(lay.lay(lanes, 0, 40).expect("a chunk").void().is_some());
            assert_eq!(lay.lay(lanes, 1, 8).err(), Some(Refused::Closed));
            assert!(!lay.open(lanes, 0), "it is open");
            assert!(!lay.open(lanes, 1), "there is none");
        });
        let mut bytes = [0; 2 * CHUNK + UNIT - 1];
        let mut rows = [LaneRow::new()];
        let mut tails = [LaneTail::default()];
        let shape = Shape {
            chunk: CHUNK,
            floor: 3,
            borrows: ONE,
        };
        assert!(Local::over(&mut bytes, shape, &mut rows, &mut tails).is_none());
        let shape = Shape { floor: 2, ..shape };
        let (lanes, mut lay) =
            Local::over(&mut bytes, shape, &mut rows, &mut tails).expect("the floor fits");
        assert_eq!(lay.lay(&lanes, 0, 8).err(), Some(Refused::Closed));
        assert!(lanes.enter(0).is_none());
        assert!(lay.open(&lanes, 0));
        assert!(lanes.enter(0).is_some_and(|turn| turn.leaves().is_none()));
    }

    /// A lane whose one record fills its chunk, all of it written, and whose writer has not given the turn
    /// back is not full: the put is to ask again. Turned red by a wait for a writer that has nothing to do.
    #[test]
    fn a_lane_whose_writer_is_leaving_is_not_full() {
        over(1, 1, 1, |lanes, lay| {
            let laid = lay.lay(lanes, 0, 40).expect("a chunk");
            let mut writer = laid.fill(1, 40).expect("the turn");
            assert!(writer.first().is_some());
            assert_eq!(lay.lay(lanes, 0, 40).err(), Some(Refused::Full));
            writer.passes();
            assert_eq!(lay.lay(lanes, 0, 40).err(), Some(Refused::Leaving));
            assert!(writer.leaves().is_none());
            assert!(lay.lay(lanes, 0, 40).expect("room").void().is_some());
        });
    }

    /// Each lane has its floor whatever another holds, borrows half of what is left, and what it borrowed
    /// is lent again once it is written. Turned red by a floor lent out, or a chunk counted to another lane.
    #[test]
    fn a_lane_borrows_and_leaves_each_other_its_floor() {
        over(8, 2, 2, |lanes, lay| {
            let fills = |lay: &mut LayEnd<'_>, lane| {
                let mut records = 0;
                while let Ok(laid) = lay.lay(lanes, lane, 8) {
                    leave(fill(laid, records));
                    records += 1;
                }
                records
            };
            assert_eq!(fills(lay, 0), 2 * (2 + 2), "its floor and half of four");
            assert_eq!(fills(lay, 1), 2 * (2 + 1), "its floor and half of two");
            assert_eq!(write(lanes.enter(0)).len(), 8);
            assert_eq!(fills(lay, 1), 2, "half of what is left");
            assert_eq!(write(lanes.enter(1)).len(), 8);
            lay.gather(lanes);
            assert_eq!(lay.pool.free(), 4);
        });
    }

    /// A lane closes once its writer and its layers are gone, hands over what it held and gives every chunk
    /// back; opened again it holds nothing of before. Turned red by a chunk or a record kept.
    #[test]
    fn a_closed_lane_hands_over_what_it_held() {
        over(4, 2, 2, |lanes, lay| {
            for n in 0..3 {
                leave(put(lay, lanes, 0, n));
            }
            let late = lay.lay(lanes, 0, 8).expect("room");
            let mut left = Vec::new();
            let mut hands = |record: Record<'_, u32>| left.push(*record.head);
            let turn = lanes.enter(0).expect("the turn");
            assert!(!lay.close(lanes, 0, &mut hands), "a writer has the turn");
            turn.hands_over();
            assert!(!lay.close(lanes, 0, &mut hands), "a layer is to come back");
            leave(fill(late, 3));
            assert!(lay.close(lanes, 0, &mut hands));
            assert!(!lay.close(lanes, 0, &mut hands), "it is closed");
            assert_eq!(left, [0, 1, 2, 3]);
            assert_eq!(lay.lay(lanes, 0, 8).err(), Some(Refused::Closed));
            assert!(lanes.enter(0).is_none());
            assert!(lay.open(lanes, 0));
            assert_eq!(lay.tails[0].held, 1);
            assert_eq!(write(put(lay, lanes, 0, 9)), [9]);
        });
    }

    /// The writer keeps what it says in a record's head, and what it writes in its bytes, from one look to
    /// the next: how a record the link took a part of goes on.
    #[test]
    fn a_record_keeps_what_its_writer_wrote_in_it() {
        over(2, 1, 1, |lanes, lay| {
            let mut writer = put(lay, lanes, 0, 1).expect("the turn");
            let record = writer.first().expect("the record");
            *record.head = 5;
            record.bytes[3] = 0xee;
            writer.hands_over();
            let mut writer = lanes.enter(0).expect("the turn");
            let record = writer.first().expect("the same record");
            assert_eq!((*record.head, record.bytes[3]), (5, 0xee));
            writer.passes();
            assert!(writer.first().is_none());
            assert!(writer.leaves().is_none());
        });
    }

    /// The laying end of one store lays nothing in another.
    #[test]
    fn a_laying_end_is_of_its_own_store() {
        over(2, 1, 1, |lanes, _| {
            over(2, 1, 1, |_, other| {
                assert_eq!(other.lay(lanes, 0, 8).err(), Some(Refused::Closed));
                assert!(!other.close(lanes, 0, &mut |_| ()));
            });
        });
    }

    /// Two threads that put, in every schedule and every store each step may read that the model checker
    /// searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use std::sync::atomic::{AtomicU32 as Written, AtomicUsize as Seen};
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicU64;
        use wz_host_sync::model::{check, scope};
        use wz_host_sync::Mutex;

        /// The store of one lane of two chunks, all of them its own.
        const TWO: Shape = Shape {
            chunk: CHUNK,
            floor: 2,
            borrows: Borrows::NONE,
        };

        /// Every record is written once, whole, in the order the hold gave, whichever thread wrote it, and
        /// none is left once both are gone. The CONTROLs are that in some schedule one wrote a record of
        /// the other's, and that in another neither did. Turned red by a turn given back without the look
        /// again, by a lane taken to its front outside the turn, and by a relaxed order of a word that says
        /// a record or a place.
        #[test]
        fn two_threads_leave_no_record_and_change_no_order() {
            let runs = Arc::new([Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&runs);
            check(move || {
                let mut bytes = [0u8; 2 * CHUNK + UNIT - 1];
                let mut rows = [LaneRow::<AtomicU64>::new()];
                let mut tails = [LaneTail::default()];
                let (lanes, mut lay) =
                    Lanes::<AtomicU64, u32>::over(&mut bytes, TWO, &mut rows, &mut tails)
                        .expect("the floor fits");
                assert!(lay.open(&lanes, 0));
                let hold = Mutex::new((lay, Vec::new()));
                // Words the search does not see: a lock of its own would order the writers of a lane, which
                // the lane's turn alone is to do.
                let (wire, written) = ([const { Written::new(0) }; 4], Seen::new(0));
                let puts = |of: u32| {
                    let mut others = false;
                    for n in [of, of + 1] {
                        let laid = {
                            let mut held = hold.lock();
                            let (lay, order) = &mut *held;
                            order.push(n);
                            lay.lay(&lanes, 0, 8).expect("two chunks hold four")
                        };
                        write_to(fill(laid, n), &mut |wrote| {
                            others |= wrote / 10 != of / 10;
                            wire[written.fetch_add(1, Ordering::Relaxed)]
                                .store(wrote, Ordering::Relaxed);
                        });
                    }
                    others
                };
                let met = scope(|threads| {
                    let other = threads.spawn(|| puts(10));
                    let one = puts(20);
                    one | other.join()
                });
                let wire = wire.map(Written::into_inner);
                let wire = &wire[..written.into_inner()];
                assert_eq!(wire, hold.lock().1, "each once, in the order laid");
                counted[usize::from(met)].fetch_add(1, Ordering::Relaxed);
            });
            assert!(
                runs.iter().all(|seen| seen.load(Ordering::Relaxed) > 0),
                "CONTROL: {runs:?}"
            );
        }

        /// One that asks for the turn as the lane opens takes no record with it. Turned red by a turn given
        /// back to nobody without the look at who asked meanwhile.
        #[test]
        fn who_asks_as_a_lane_opens_leaves_no_record() {
            check(|| {
                let mut bytes = [0u8; 2 * CHUNK + UNIT - 1];
                let mut rows = [LaneRow::<AtomicU64>::new()];
                let mut tails = [LaneTail::default()];
                let (lanes, mut lay) =
                    Lanes::<AtomicU64, u32>::over(&mut bytes, TWO, &mut rows, &mut tails)
                        .expect("the floor fits");
                let wrote = scope(|threads| {
                    let other = threads.spawn(|| write(lanes.enter(0)));
                    assert!(lay.open(&lanes, 0));
                    let laid = lay.lay(&lanes, 0, 8).expect("room");
                    let mut wrote = write(fill(laid, 1));
                    wrote.extend(other.join());
                    wrote
                });
                assert_eq!(wrote, [1]);
            });
        }
    }
}

/// Two threads that put and write, read by the interpreter alone (the `miri` lane): whether one reaches a
/// byte of a record while the other still may is a fact of the memory the model checker, which sees the
/// atomics and not the bytes, cannot see. Clippy compiles it too, so it is kept.
#[cfg(all(test, target_has_atomic = "64"))]
#[cfg(any(miri, clippy))]
mod interpreted {
    extern crate std;

    use core::sync::atomic::AtomicU64;
    use std::vec::Vec;

    use wz_host_sync::Mutex;

    use super::{LaneRow, LaneTail, Lanes, Refused, Shape};
    use crate::lent_share::Borrows;

    /// Turned red by a side that reaches a record's bytes outside its turn of them.
    #[test]
    fn two_threads_race_on_no_byte() {
        const RECORDS: u32 = 24;
        let mut bytes = [0u8; 3 * 64 + 7];
        let mut rows = [LaneRow::<AtomicU64>::new()];
        let mut tails = [LaneTail::default()];
        let shape = Shape {
            chunk: 64,
            floor: 3,
            borrows: Borrows::NONE,
        };
        let (lanes, mut lay) =
            Lanes::<AtomicU64, u32>::over(&mut bytes, shape, &mut rows, &mut tails)
                .expect("the floor fits");
        assert!(lay.open(&lanes, 0));
        let hold = Mutex::new(lay);
        let wrote = Mutex::new(Vec::new());
        let puts = |of: u32| {
            for n in of..of + RECORDS {
                let mut laid = loop {
                    let asked = hold.lock().lay(&lanes, 0, 8);
                    match asked {
                        Ok(laid) => break laid,
                        Err(Refused::Full | Refused::Leaving) => std::thread::yield_now(),
                        Err(other) => panic!("{other:?}"),
                    }
                };
                laid.bytes_mut().fill(n as u8);
                let mut turn = laid.fill(n, 8);
                while let Some(mut writer) = turn {
                    while let Some(record) = writer.first() {
                        assert_eq!(record.bytes, [*record.head as u8; 8]);
                        record.bytes.fill(0xff);
                        wrote.lock().push(*record.head);
                        writer.passes();
                    }
                    turn = writer.leaves();
                }
            }
        };
        std::thread::scope(|threads| {
            threads.spawn(|| puts(100));
            puts(0);
        });
        let mut wrote = wrote.into_inner();
        let of_one: Vec<u32> = wrote.iter().copied().filter(|n| *n < RECORDS).collect();
        assert!(of_one.is_sorted(), "each thread's in its order");
        wrote.sort_unstable();
        assert!(wrote.into_iter().eq((0..RECORDS).chain(100..100 + RECORDS)));
    }
}
