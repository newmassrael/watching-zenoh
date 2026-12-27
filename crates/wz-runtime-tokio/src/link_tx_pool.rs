// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! ARCHITECTURE section 9.1 on the AP links: the TRANSMIT POOL a link's
//! outbound frames live in, and the generated lifecycle that governs each slot.
//!
//! ## What this replaces
//!
//! A write half used to hand its writer task an owned vector per frame: the
//! stream links drew it from a spare list of at most four buffers of at most
//! 16 KiB, the datagram links copied every frame into a fresh one, and the
//! generated pools' transmit lifecycle governed none of it. Under
//! `runtime-zero-copy` a link's writer queue owns its own [`TxPools`] and every
//! outbound byte lies in one of its slots, from the lend to the end of the
//! write.
//!
//! | what happens to the slot | edge of the generated pool |
//! |---|---|
//! | a frame needs a slot and none of its lane has room | `pool_acquire_for_encode` (free to cpu-mut) |
//! | the frame is encoded into it (a lend) or copied in (the byte door) | none: the slot stays cpu-mut while the CPU may still write it |
//! | the writer takes it off its lane | `link_arm_tx` (cpu-mut to dma-armed-tx) |
//! | the writer begins the write | `dma_start_tx` (to dma-busy-tx) |
//! | the write ended, written or failed | `tx_complete` (dma-busy-tx to free) |
//! | taken but never started (the writer stopped first) | `un_arm_tx` then `pool_return` |
//! | never taken (the queue was dropped, or a lend was given back empty) | `pool_return` (cpu-mut to free) |
//!
//! On this row of ARCHITECTURE section 9.5 the bus master is the kernel's copy out
//! of the slot (or, for the QUIC datagram link, quinn holding the bytes until it
//! has packetised them), so "start" and "complete" bracket the write; the edge
//! actions are the no-op the epoll row names. A failed write has ended too, which
//! is why it takes the completion edge and not the un-arm one: the generated
//! lifecycle has no other edge out of dma-busy-tx.
//!
//! ## Two shapes of pool
//!
//! * A STREAM or SERIAL link owns one size class, `session_tx_pool_ap`, whose
//!   slot holds the largest frame such a link can be handed (the const
//!   assertion below fails the build otherwise). Frames pack back to back in a
//!   lane's newest slot, because on a byte stream the concatenation is the wire,
//!   which keeps the class's sixteen slots enough for the lanes' byte bound.
//! * A DATAGRAM link (UDP, QUIC datagram, websocket, multicast) owns two:
//!   `session_tx_pool_ap_small` sized for the datagrams the sessions send, and
//!   `session_tx_pool_ap` for the rest. A datagram is its own boundary, so a slot
//!   carries one frame and nothing is packed; a frame takes the smallest class it
//!   fits and, when that class is out, the next larger one. Each class's
//!   per-link BUDGET is derived from the queue shape ([`TxPools::size_budgets`]),
//!   so the slot counts follow the configuration that sizes the lanes.
//!
//! ## The accounting
//!
//! [`TxPoolStats`] counts each edge as it is taken, beside the pools' own
//! `free_count` and `slot_state`.

/// The largest frame a stream write half can hand its writer: the 4-byte
/// lowlatency prefix and a `u16::MAX` payload.
pub const MAX_STREAM_FRAME: usize = 4 + u16::MAX as usize;

// THE DIMENSION THE LARGE CLASS EXISTS FOR, enforced at COMPILE time, as
// `link_rx_pool` enforces it for the receive table: a slot that could not hold
// the largest frame would turn that frame back into a heap vector. Every
// datagram (at most 65507 bytes of UDP, a 65535-byte batch on the others) is
// under it too.
const _: () = assert!(
    crate::session_tx_pool_ap::SLOT_SIZE >= MAX_STREAM_FRAME,
    "the large transmit class must hold prefix + u16::MAX payload"
);

/// The datagram the sessions send in steady state: `UDP_LINK_MTU`, zenoh-pico's
/// 1450, and above every QUIC datagram quinn's path-MTU bound admits. The small
/// class must hold it (`sources/network/session_tx_pool_ap_small.scxml`).
pub const STEADY_DATAGRAM: usize = 1450;

const _: () = assert!(
    crate::session_tx_pool_ap_small::SLOT_SIZE >= STEADY_DATAGRAM,
    "the small transmit class must hold the steady-state datagram"
);
const _: () = assert!(
    crate::session_tx_pool_ap_small::SLOT_SIZE < crate::session_tx_pool_ap::SLOT_SIZE,
    "the classes are ordered small then large"
);

/// A slot's place in the generated lifecycle, one enum for every class (the
/// emits each declare their own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxSlotState {
    Free,
    CpuMut,
    DmaArmedTx,
    DmaBusyTx,
    DmaArmedRx,
    DmaBusyRx,
    CpuRef,
}

/// What a link's transmit pool has done since it was built. Each slot acquired
/// is counted once in `acquired`, and then once in exactly one of `returned`
/// (never armed), `completed` (its write ended) or `unarmed` (armed, never
/// started) when it goes home.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxPoolStats {
    /// Slots taken off the freelist for a lane.
    pub acquired: u64,
    /// Frames encoded into a slot by a lend and committed.
    pub lent: u64,
    /// Frames copied into a slot by the byte door.
    pub copied: u64,
    /// Slots the writer took off a lane (cpu-mut to dma-armed-tx).
    pub armed: u64,
    /// Writes the writer began from a slot (to dma-busy-tx).
    pub started: u64,
    /// Writes that ended, written or failed (dma-busy-tx to free).
    pub completed: u64,
    /// Of those, the writes that failed or were abandoned mid-write.
    pub failed: u64,
    /// Slots armed and never started, un-armed and returned.
    pub unarmed: u64,
    /// Slots returned without being armed: a lend given back empty, or a lane
    /// dropped with its queue.
    pub returned: u64,
}

impl std::ops::Add for TxPoolStats {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self {
            acquired: self.acquired + o.acquired,
            lent: self.lent + o.lent,
            copied: self.copied + o.copied,
            armed: self.armed + o.armed,
            started: self.started + o.started,
            completed: self.completed + o.completed,
            failed: self.failed + o.failed,
            unarmed: self.unarmed + o.unarmed,
            returned: self.returned + o.returned,
        }
    }
}

/// One generated `sce:kind="buffer-pool"` table, as the transmit side walks it.
///
/// Every emit has the same author API under its own type names, so this is that
/// API once, implemented for each table by `impl_tx_table!`. The method names
/// differ from the emit's on purpose: an inherent method of the same name would
/// win the call and these would recurse.
pub trait TxTable: Send + 'static {
    /// The handle the emit gives for a slot the CPU writes (`Slot<CpuMut>`).
    type Mut: Send;
    const SLOT_SIZE: usize;
    const SLOT_COUNT: usize;
    fn take_free(&mut self) -> Option<Self::Mut>;
    fn index_of(slot: &Self::Mut) -> usize;
    fn base_of(&mut self, slot: &mut Self::Mut) -> *mut u8;
    fn return_free(&mut self, slot: Self::Mut);
    fn arm_tx(&mut self, slot: Self::Mut);
    fn armed_base(&self, idx: usize) -> Option<*const u8>;
    /// # Safety
    /// The write of armed slot `idx` is about to begin.
    unsafe fn start_tx(&mut self, idx: usize) -> bool;
    /// # Safety
    /// The write of busy slot `idx` has ended.
    unsafe fn complete_tx(&mut self, idx: usize) -> bool;
    /// # Safety
    /// Armed slot `idx` will never be started.
    unsafe fn unarm_tx(&mut self, idx: usize) -> Option<Self::Mut>;
    fn free_slots(&self) -> usize;
    fn state_of(&self, idx: usize) -> Option<TxSlotState>;
}

macro_rules! impl_tx_table {
    ($module:ident, $table:ident) => {
        const _: () = assert!(
            crate::$module::SlotState::Free as u8 == 0,
            "a pool of zeroes is a pool of free slots only while free is the state 0"
        );
        impl TxTable for crate::$module::$table {
            type Mut = crate::$module::Slot<crate::$module::CpuMut>;
            const SLOT_SIZE: usize = crate::$module::SLOT_SIZE;
            const SLOT_COUNT: usize = crate::$module::SLOT_COUNT;
            fn take_free(&mut self) -> Option<Self::Mut> {
                self.pool_acquire_for_encode()
            }
            fn index_of(slot: &Self::Mut) -> usize {
                slot.idx()
            }
            fn base_of(&mut self, slot: &mut Self::Mut) -> *mut u8 {
                slot.write(self).as_mut_ptr()
            }
            fn return_free(&mut self, slot: Self::Mut) {
                slot.pool_return(self)
            }
            fn arm_tx(&mut self, slot: Self::Mut) {
                slot.link_arm_tx(self)
            }
            fn armed_base(&self, idx: usize) -> Option<*const u8> {
                self.dma_armed_tx_ptr(idx)
            }
            unsafe fn start_tx(&mut self, idx: usize) -> bool {
                // SAFETY: the caller's contract.
                unsafe { self.dma_start_tx(idx) }
            }
            unsafe fn complete_tx(&mut self, idx: usize) -> bool {
                // SAFETY: the caller's contract.
                unsafe { self.tx_complete(idx) }
            }
            unsafe fn unarm_tx(&mut self, idx: usize) -> Option<Self::Mut> {
                // SAFETY: the caller's contract.
                unsafe { self.un_arm_tx(idx) }
            }
            fn free_slots(&self) -> usize {
                self.free_count()
            }
            fn state_of(&self, idx: usize) -> Option<TxSlotState> {
                use crate::$module::SlotState as S;
                self.slot_state(idx).map(|state| match state {
                    S::Free => TxSlotState::Free,
                    S::CpuMut => TxSlotState::CpuMut,
                    S::DmaArmedTx => TxSlotState::DmaArmedTx,
                    S::DmaBusyTx => TxSlotState::DmaBusyTx,
                    S::DmaArmedRx => TxSlotState::DmaArmedRx,
                    S::DmaBusyRx => TxSlotState::DmaBusyRx,
                    S::CpuRef => TxSlotState::CpuRef,
                })
            }
        }
    };
}

impl_tx_table!(session_tx_pool_ap, SessionTxPoolAp);
impl_tx_table!(session_tx_pool_ap_small, SessionTxPoolApSmall);

/// One size class of a link's pool, named by slot index: the generated table, the
/// emit's handle for every slot the CPU holds (so each edge is still taken through
/// the phantom-typed API), the class's per-link budget and its counters.
pub trait TxClass: Send {
    /// Bytes per slot.
    fn slot_size(&self) -> usize;
    /// Slots in the table.
    fn capacity(&self) -> usize;
    /// How many of them this link may hold at once.
    fn budget(&self) -> usize;
    fn set_budget(&mut self, budget: usize);
    /// Slots off the freelist now, by the table's own count.
    fn in_use(&self) -> usize {
        self.capacity() - self.free_count()
    }
    /// Whether one more slot may be taken: under budget, and free.
    fn has_room(&self) -> bool {
        self.in_use() < self.budget() && self.free_count() > 0
    }
    /// A free slot for the CPU to write (free to cpu-mut), within budget:
    /// its index and its first byte.
    fn acquire(&mut self) -> Option<(usize, *mut u8)>;
    /// Give back a slot never armed (cpu-mut to free).
    fn give_back(&mut self, idx: usize) -> bool;
    /// The writer takes slot `idx` (cpu-mut to dma-armed-tx): its first byte by
    /// the table's own answer for an armed slot.
    fn arm(&mut self, idx: usize) -> Option<*const u8>;
    /// Dma-armed-tx to dma-busy-tx; `false` when not armed.
    fn start(&mut self, idx: usize) -> bool;
    /// Dma-busy-tx to free; `false` when not busy.
    fn complete(&mut self, idx: usize, written: bool) -> bool;
    /// Dma-armed-tx to cpu-mut to free; `false` when not armed.
    fn unarm(&mut self, idx: usize) -> bool;
    fn free_count(&self) -> usize;
    fn slot_state(&self, idx: usize) -> Option<TxSlotState>;
    fn stats(&self) -> TxPoolStats;
    fn note_lent(&mut self);
    fn note_copied(&mut self);
}

/// One class over generated table `T`.
pub struct TxPool<T: TxTable> {
    table: Box<T>,
    /// The emit's handle for each slot the CPU holds (cpu-mut), by index.
    held: Vec<Option<T::Mut>>,
    budget: usize,
    stats: TxPoolStats,
}

impl<T: TxTable> TxPool<T> {
    /// A class of free slots with its whole table as budget, built without a
    /// stack temporary (the table is allocated zeroed; see `link_rx_pool`).
    pub fn new() -> Self {
        Self {
            table: zeroed_table::<T>(),
            held: (0..T::SLOT_COUNT).map(|_| None).collect(),
            budget: T::SLOT_COUNT,
            stats: TxPoolStats::default(),
        }
    }
}

impl<T: TxTable> Default for TxPool<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: TxTable> TxClass for TxPool<T> {
    fn slot_size(&self) -> usize {
        T::SLOT_SIZE
    }
    fn capacity(&self) -> usize {
        T::SLOT_COUNT
    }
    fn budget(&self) -> usize {
        self.budget
    }
    fn set_budget(&mut self, budget: usize) {
        self.budget = budget.min(T::SLOT_COUNT);
    }
    fn acquire(&mut self) -> Option<(usize, *mut u8)> {
        if self.in_use() >= self.budget {
            return None;
        }
        let mut slot = self.table.take_free()?;
        let idx = T::index_of(&slot);
        let base = self.table.base_of(&mut slot);
        self.held[idx] = Some(slot);
        self.stats.acquired += 1;
        Some((idx, base))
    }
    fn give_back(&mut self, idx: usize) -> bool {
        let Some(slot) = self.held.get_mut(idx).and_then(Option::take) else {
            return false;
        };
        self.table.return_free(slot);
        self.stats.returned += 1;
        true
    }
    fn arm(&mut self, idx: usize) -> Option<*const u8> {
        let slot = self.held.get_mut(idx).and_then(Option::take)?;
        self.table.arm_tx(slot);
        self.stats.armed += 1;
        self.table.armed_base(idx)
    }
    fn start(&mut self, idx: usize) -> bool {
        // SAFETY: the "peripheral" on this row is the writer's own write of the
        // slot's bytes, which the caller is about to begin; the table refuses a
        // slot that is not armed, so no other slot moves.
        let started = unsafe { self.table.start_tx(idx) };
        if started {
            self.stats.started += 1;
        }
        started
    }
    fn complete(&mut self, idx: usize, written: bool) -> bool {
        // SAFETY: the write the slot was started for has ended, so nothing reads
        // the slot any more; the table refuses a slot that is not busy.
        let done = unsafe { self.table.complete_tx(idx) };
        if done {
            self.stats.completed += 1;
            if !written {
                self.stats.failed += 1;
            }
        }
        done
    }
    fn unarm(&mut self, idx: usize) -> bool {
        // SAFETY: the slot was armed and its write never began, so nothing reads
        // it; the table refuses a slot that is not armed.
        match unsafe { self.table.unarm_tx(idx) } {
            Some(slot) => {
                self.table.return_free(slot);
                self.stats.unarmed += 1;
                true
            }
            None => false,
        }
    }
    fn free_count(&self) -> usize {
        self.table.free_slots()
    }
    fn slot_state(&self, idx: usize) -> Option<TxSlotState> {
        self.table.state_of(idx)
    }
    fn stats(&self) -> TxPoolStats {
        self.stats
    }
    fn note_lent(&mut self) {
        self.stats.lent += 1;
    }
    fn note_copied(&mut self) {
        self.stats.copied += 1;
    }
}

/// A link's transmit pool: its size classes, smallest first, and whether frames
/// pack into a slot (a byte stream) or take one each (a datagram).
pub struct TxPools {
    packs: bool,
    classes: Vec<Box<dyn TxClass>>,
}

impl TxPools {
    /// A stream or serial link's pool: the one large class, packing.
    pub fn stream() -> Self {
        Self {
            packs: true,
            classes: vec![Box::new(
                TxPool::<crate::session_tx_pool_ap::SessionTxPoolAp>::new(),
            )],
        }
    }

    /// A datagram link's pool: the small class and the large one, one frame per
    /// slot. The budgets start at the tables' sizes; the queue sizes them from
    /// its shape ([`Self::size_budgets`]).
    pub fn datagram() -> Self {
        Self {
            packs: false,
            classes: vec![
                Box::new(TxPool::<
                    crate::session_tx_pool_ap_small::SessionTxPoolApSmall,
                >::new()),
                Box::new(TxPool::<crate::session_tx_pool_ap::SessionTxPoolAp>::new()),
            ],
        }
    }

    /// Whether frames pack back to back into a slot.
    pub fn packs(&self) -> bool {
        self.packs
    }

    /// The largest frame a slot of this pool holds.
    pub fn max_frame(&self) -> usize {
        self.classes.last().map_or(0, |c| c.slot_size())
    }

    /// Bytes per slot of class `class`.
    pub fn slot_size(&self, class: usize) -> usize {
        self.classes[class].slot_size()
    }

    /// Whether some class may hand out one more slot.
    pub fn has_room(&self) -> bool {
        self.classes.iter().any(|c| c.has_room())
    }

    /// Whether a class that holds a frame of `need` bytes may hand out one more
    /// slot: [`Self::has_room`] for THAT frame. A frame only the large class
    /// holds gets no room from a small class with slots to spare.
    pub fn has_room_for(&self, need: usize) -> bool {
        self.classes
            .iter()
            .any(|c| c.slot_size() >= need && c.has_room())
    }

    /// A slot for a frame of `need` bytes: the smallest class that holds it and
    /// has room, else the next larger one. Its class, index and first byte.
    pub fn acquire(&mut self, need: usize) -> Option<(usize, usize, *mut u8)> {
        self.classes
            .iter_mut()
            .enumerate()
            .filter(|(_, c)| c.slot_size() >= need)
            .find_map(|(class, c)| c.acquire().map(|(idx, base)| (class, idx, base)))
    }

    /// Class `class` of this pool.
    pub fn class(&mut self, class: usize) -> &mut dyn TxClass {
        self.classes[class].as_mut()
    }

    /// Class `class`, read-only.
    pub fn class_ref(&self, class: usize) -> &dyn TxClass {
        self.classes[class].as_ref()
    }

    /// How many classes there are.
    pub fn classes(&self) -> usize {
        self.classes.len()
    }

    /// Free slots over every class.
    pub fn free_count(&self) -> usize {
        self.classes.iter().map(|c| c.free_count()).sum()
    }

    /// Slots over every class.
    pub fn capacity(&self) -> usize {
        self.classes.iter().map(|c| c.capacity()).sum()
    }

    /// R3247 — how many slots this link may hold at once, over every class: the
    /// sum of the class budgets, so the most batches its queue can have on its
    /// lanes (each batch holds one slot).
    pub fn budget(&self) -> usize {
        self.classes.iter().map(|c| c.budget()).sum()
    }

    /// Counters over every class.
    pub fn stats(&self) -> TxPoolStats {
        self.classes
            .iter()
            .fold(TxPoolStats::default(), |sum, c| sum + c.stats())
    }

    /// R3239 — size each class's per-link BUDGET from the queue's lanes, the
    /// rule `sources/network/session_tx_pool_ap_small.scxml` derives: per lane,
    /// `ceil(bound / slot_size) + 1` (the lane's byte bound filled with frames
    /// of the slot's size, plus the one frame that may take the lane past its
    /// bound), summed over the lanes, and clamped to the table. `lane_bounds`
    /// are the lanes' bounds in bytes, `queue_size * batch_bytes` each, which
    /// the queue takes from the configuration through its session's shape.
    ///
    /// A packing pool keeps its whole table: its frames share slots, so the
    /// byte bound, not a count, is what limits it.
    pub fn size_budgets(&mut self, lane_bounds: &[usize]) {
        if self.packs {
            return;
        }
        for class in &mut self.classes {
            let size = class.slot_size();
            let budget: usize = lane_bounds.iter().map(|b| b.div_ceil(size) + 1).sum();
            class.set_budget(budget);
        }
    }
}

/// Table `T`, allocated ZEROED and owned through a box, so no temporary of its
/// size is ever put on the stack. `link_rx_pool::heap_pool` gives the full
/// argument; the zero pattern is a table of free slots because every byte of a
/// slot is a plain byte and the free state is 0 (asserted per table above).
fn zeroed_table<T: TxTable>() -> Box<T> {
    // SAFETY: `alloc_zeroed` returns a block of `Layout::new::<T>()`, sized and
    // aligned for it, and the all-zero pattern is a valid generated table (its
    // storage is bytes and its states read free), so the block holds an
    // initialised value before `from_raw` owns it.
    let table = unsafe {
        let layout = core::alloc::Layout::new::<T>();
        let raw = std::alloc::alloc_zeroed(layout) as *mut T;
        if raw.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        Box::from_raw(raw)
    };
    // In every build, as `link_rx_pool::heap_pool` checks: one scan of the slot states, made
    // once when the table is built.
    assert_eq!(
        table.free_slots(),
        T::SLOT_COUNT,
        "the zero pattern is no longer the pool's initial state"
    );
    table
}

/// These walk the module's unsafe code, and stay for as long as it ships: the interpreter's lane
/// reads that code by them. What the engine promises of a frame's bytes is held in
/// `wz-runtime-coop` and `wz-session-core`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_tx_pool_ap::{SessionTxPoolAp, SLOT_COUNT};

    fn large() -> TxPool<SessionTxPoolAp> {
        TxPool::new()
    }

    /// The largest stream frame is writable end to end in one large slot, which
    /// is what makes the const assertion a live property rather than arithmetic.
    #[test]
    fn the_largest_stream_frame_fits_one_slot() {
        let mut pool = large();
        let (idx, base) = pool.acquire().expect("a fresh pool has slots");
        // SAFETY: `base` is the first byte of a slot of SLOT_SIZE bytes this test
        // holds for writing, and MAX_STREAM_FRAME <= SLOT_SIZE.
        unsafe { base.add(MAX_STREAM_FRAME - 1).write(0xAB) };
        assert!(pool.give_back(idx));
        assert_eq!(pool.free_count(), SLOT_COUNT);
    }

    /// The writer's walk, read off the table's own states: acquired, armed,
    /// started, complete, and free again.
    #[test]
    fn a_written_slot_walks_the_transmit_arms_and_goes_home() {
        let mut pool = large();
        let (idx, _) = pool.acquire().expect("free");
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::CpuMut));
        assert!(pool.arm(idx).is_some());
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::DmaArmedTx));
        assert!(pool.start(idx));
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::DmaBusyTx));
        assert!(pool.complete(idx, true));
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::Free));
        assert_eq!(pool.free_count(), SLOT_COUNT);
        let stats = pool.stats();
        assert_eq!(
            (stats.acquired, stats.armed, stats.started, stats.completed),
            (1, 1, 1, 1)
        );
    }

    /// A second completion is refused by the generated edge, so a writer that
    /// completed twice cannot free a slot a later frame is being written into.
    #[test]
    fn a_second_completion_is_refused() {
        let mut pool = large();
        let (idx, _) = pool.acquire().expect("free");
        pool.arm(idx).expect("armed");
        assert!(pool.start(idx));
        assert!(pool.complete(idx, true));
        let (next, _) = pool.acquire().expect("free");
        assert_eq!(next, idx, "the freed slot is the next one taken");
        assert!(
            !pool.complete(idx, true),
            "completing again must not free the slot the next frame holds"
        );
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::CpuMut));
        assert!(pool.give_back(next));
    }

    /// A write cannot start from a slot that was never armed: skipping the arm
    /// is refused, and the slot stays the sender's.
    #[test]
    fn a_start_without_an_arm_is_refused() {
        let mut pool = large();
        let (idx, _) = pool.acquire().expect("free");
        assert!(!pool.start(idx), "cpu-mut has no edge to dma-busy-tx");
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::CpuMut));
        assert!(pool.give_back(idx));
        assert_eq!(pool.free_count(), SLOT_COUNT);
    }

    /// An armed slot whose write never began goes home through un-arm, and only
    /// an armed one does; a slot not held cannot be given back or armed.
    #[test]
    fn an_armed_slot_never_started_is_unarmed_and_returned() {
        let mut pool = large();
        let (idx, _) = pool.acquire().expect("free");
        pool.arm(idx).expect("armed");
        assert!(!pool.give_back(idx), "an armed slot is not the CPU's");
        assert!(pool.unarm(idx));
        assert_eq!(pool.slot_state(idx), Some(TxSlotState::Free));
        assert!(!pool.unarm(idx), "a free slot is not armed");
        assert!(pool.arm(idx).is_none(), "nor can a free slot be armed");
        assert_eq!(pool.stats().unarmed, 1);
    }
}
