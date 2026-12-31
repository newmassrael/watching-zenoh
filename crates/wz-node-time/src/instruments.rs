// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's instruments: the event log every C ABI's doors write and read (`event-ring`) and
//! the registry of the clocks a program registers (`clock-source`), owned by one object of the
//! process that opens when an ABI's first object reserves the process's block and carves each
//! instrument's slots from it, and lets go when that ABI gives the block back.
//!
//! The doors hold no handle of it: the instruments are the process's, so one `static` names their
//! owner, and its state is explicit. It is one of three: not yet opened, open, or released. A
//! door is refused by name in the first and the last ([`Closed`]), and nothing reaches the block
//! but through the owner while it is open.
//!
//! # Opening and letting go
//!
//! The opener hands the owner a block of the bytes [`block_layout`] asks for the slots the
//! process's runtime limits lend the instruments ([`Slots`]: the log's `EVENT_RING_SLOTS` and the
//! registry's `CLOCK_SOURCES`, read from the snapshot the program stated before its first object),
//! and gets a token of that opening ([`Opened`]). Only the
//! token releases the instruments, so an ABI releases only what it opened: two ABIs linked into one
//! process share the owner, and the second to open finds it open and uses it
//! ([`OpenRefused::AlreadyOpen`]), its block left untouched. After a release the next opening
//! opens again, under a new generation.
//!
//! # Readers never see a block let go
//!
//! A door enters the owner for the length of one call ([`Instruments::enter`]). It counts itself
//! in, then reads the state word again: if the word moved (a release began, or a release and a new
//! opening came and went) it counts itself out and looks again. A release moves the word first,
//! then waits until no door is in, and only then drops the log, takes the registry's slots back and
//! marks the instruments released. Both sides use sequentially consistent operations, so of a door
//! counting itself in and a release moving the word at once, one sees the other.
//!
//! A node reading the time does not enter: it reads the registry under the registry's own lock
//! (`Instruments::clocks`), which holds no source while the instruments are not open, so the
//! system clock answers then. It calls a program's clock out of the lock and out of the block, from
//! a copy of its own, so a release does not wait for a clock being read.
//!
//! The clocks held at a release are handed to its caller ([`Released`]), who lets go of them once it
//! holds no lock a drop of the program's may ask for, and frees the block after that.

use core::alloc::Layout;
#[cfg(feature = "event-ring")]
use core::cell::UnsafeCell;
#[cfg(feature = "event-ring")]
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

#[cfg(feature = "event-ring")]
use wz_session_core::event_ring::{RingRefused, MAX_SLOTS};
#[cfg(feature = "event-ring")]
use wz_session_core::policy::SessionPolicy;
use wz_session_core::process_limits::ProcessRows;

#[cfg(feature = "clock-source")]
use crate::clock_registry::{ClockRegistry, ClockSlot, RegisteredOrSystem, TakenBack};
#[cfg(feature = "event-ring")]
use crate::event_log::{EventLog, Slot};

/// The state of the instruments: the low bits of the state word, under the generation.
const UNOPENED: u32 = 0;
const OPENING: u32 = 1;
const OPEN: u32 = 2;
const CLOSING: u32 = 3;
const RELEASED: u32 = 4;
const STATE_BITS: u32 = 3;
const STATE_MASK: u32 = (1 << STATE_BITS) - 1;

const fn state_of(word: u32) -> u32 {
    word & STATE_MASK
}

const fn generation_of(word: u32) -> u32 {
    word >> STATE_BITS
}

const fn word(generation: u32, state: u32) -> u32 {
    (generation << STATE_BITS) | state
}

/// Where the instruments stand, as a door sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// No ABI has opened them yet.
    Unopened,
    /// Open: the doors reach the log.
    Open,
    /// The ABI that opened them gave the block back; the next opening opens them again.
    Released,
}

/// Why a door does not reach the instruments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// No ABI has opened them: the program has made no first object.
    NotOpen,
    /// The ABI that opened them gave the block back, and no first object has opened them since.
    Released,
}

/// Why an opening did not open the instruments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenRefused {
    /// They are open already, by another ABI of the process or an earlier first object: the
    /// opener uses them as they are, and the block it handed is untouched.
    AlreadyOpen,
    /// The block is not aligned as the slots ask, or is shorter than they are.
    BlockTooSmall,
    /// The log's slots cannot be a ring
    /// ([`EventRing::new`](wz_session_core::event_ring::EventRing::new)).
    #[cfg(feature = "event-ring")]
    Ring(RingRefused),
    /// The memory the opener reserves from has none to give, or the slots are more than an
    /// address space holds.
    NoMemory,
}

/// Why a release did not let the instruments go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseRefused {
    /// The token is not of the opening that holds the instruments: they were released and opened
    /// again since, or are not open.
    NotTheOpener,
}

/// The token of one opening: what releases the instruments it opened, and nothing else.
#[derive(Debug)]
#[must_use = "the token is what releases the instruments it opened"]
pub struct Opened {
    generation: u32,
}

/// What a release let go of, which lies in the instruments' block until this goes: the clocks the
/// program registered, whose drops run as it does.
#[must_use = "the drops are the program's, run with no lock held, before the block goes"]
pub struct Released {
    #[cfg(feature = "clock-source")]
    clocks: Option<TakenBack<'static>>,
}

impl Released {
    /// Run the drops of the clocks held at the release, on the calling thread, which holds no lock
    /// a drop of the program's may ask for.
    pub fn let_go(self) {
        #[cfg(feature = "clock-source")]
        drop(self.clocks);
    }

    /// Run none of the drops: for an image being unloaded, which does not call the program.
    pub fn abandon(self) {
        #[cfg(feature = "clock-source")]
        core::mem::forget(self.clocks);
    }
}

/// How many slots each instrument lays in the block an opening is handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slots {
    /// The event log's records (`EVENT_RING_SLOTS`), at least one.
    #[cfg(feature = "event-ring")]
    pub log: usize,
    /// The places of the clocks a program registers (`CLOCK_SOURCES`); none accepts no clock.
    #[cfg(feature = "clock-source")]
    pub clocks: usize,
}

impl Slots {
    /// The slots the rows the process's runtime limits lend give each instrument.
    pub const fn of(rows: &ProcessRows) -> Self {
        Self {
            #[cfg(feature = "event-ring")]
            log: rows.event_ring_slots,
            #[cfg(feature = "clock-source")]
            clocks: rows.clock_sources,
        }
    }
}

/// Where each instrument's slots lie in a block: the layout of the whole, the log's slots from
/// its start and the registry's after them.
struct Placed {
    layout: Layout,
    #[cfg(feature = "clock-source")]
    clocks_at: usize,
}

// Out of line: the size of the block, where it lies and where each instrument lies in it are asked
// in turn, and each inlined copy carried the checks of every step.
#[inline(never)]
fn placed(slots: Slots) -> Option<Placed> {
    let layout = Layout::new::<()>();
    #[cfg(feature = "event-ring")]
    let layout = layout
        .extend(Layout::array::<Slot>(slots.log).ok()?)
        .ok()?
        .0;
    #[cfg(feature = "clock-source")]
    let (layout, clocks_at) = layout
        .extend(Layout::array::<ClockSlot>(slots.clocks).ok()?)
        .ok()?;
    Some(Placed {
        layout: layout.pad_to_align(),
        #[cfg(feature = "clock-source")]
        clocks_at,
    })
}

/// The layout of the block the instruments of `slots` lie in, of no byte where they have none:
/// `None` past what an address space holds.
pub fn block_layout(slots: Slots) -> Option<Layout> {
    placed(slots).map(|placed| placed.layout)
}

/// The owner of the instruments: a state word, the count of doors in, the log, written only while
/// no door can be in, and the registry of the program's clocks, lent its slots while they are
/// open.
pub struct Instruments {
    word: AtomicU32,
    users: AtomicU32,
    #[cfg(feature = "event-ring")]
    log: UnsafeCell<MaybeUninit<EventLog<'static>>>,
    #[cfg(feature = "clock-source")]
    clocks: ClockRegistry<'static>,
}

// SAFETY: the log is written only by an opening between `OPENING` and `OPEN` and dropped only by a
// release between `CLOSING` and `RELEASED`, each the one thread that moved the word there; doors
// read it only while the word is `OPEN` and they are counted in, which a release waits out.
#[cfg(feature = "event-ring")]
unsafe impl Sync for Instruments {}

/// A door's entry into open instruments, which keeps a release waiting until it is dropped.
pub struct Entered<'a> {
    owner: &'a Instruments,
}

#[cfg(feature = "event-ring")]
impl Entered<'_> {
    /// The log of the instruments entered.
    pub fn log(&self) -> &EventLog<'static> {
        // SAFETY: the entry was counted in while the word was `OPEN`, so the log is written, and a
        // release drops it only once no entry is counted.
        unsafe { (*self.owner.log.get()).assume_init_ref() }
    }
}

impl Drop for Entered<'_> {
    fn drop(&mut self) {
        self.owner.users.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Instruments {
    /// Instruments not yet opened.
    pub const fn new() -> Self {
        Self {
            word: AtomicU32::new(word(0, UNOPENED)),
            users: AtomicU32::new(0),
            #[cfg(feature = "event-ring")]
            log: UnsafeCell::new(MaybeUninit::uninit()),
            #[cfg(feature = "clock-source")]
            clocks: ClockRegistry::new(),
        }
    }

    /// Where they stand. An opening or a release under way reads as the state it leaves.
    pub fn standing(&self) -> Standing {
        match state_of(self.word.load(Ordering::SeqCst)) {
            OPEN | CLOSING => Standing::Open,
            RELEASED => Standing::Released,
            _ => Standing::Unopened,
        }
    }

    /// Open the instruments over `bytes` bytes at `block`, laid as [`block_layout`] of `slots`
    /// says: the log's slots (written empty unless `zeroed` says the block is zero already) and
    /// the registry's places, lent to it empty. Refused, the block untouched, when they are open
    /// already, the block is short of the slots or not aligned as they ask, or the log's slots
    /// cannot be a ring.
    ///
    /// # Safety
    /// The `bytes` bytes at `block` are writable and used by nothing else from now until the
    /// token's release returns, or for the rest of the process when it is never released; when
    /// `zeroed`, every one of them is zero.
    pub unsafe fn open(
        &self,
        block: NonNull<u8>,
        bytes: usize,
        zeroed: bool,
        slots: Slots,
    ) -> Result<Opened, OpenRefused> {
        #[cfg(feature = "event-ring")]
        {
            if slots.log == 0 {
                return Err(OpenRefused::Ring(RingRefused::NoSlot));
            }
            if slots.log > MAX_SLOTS {
                return Err(OpenRefused::Ring(RingRefused::PastMaxSlots));
            }
        }
        let placed = placed(slots).ok_or(OpenRefused::NoMemory)?;
        if placed.layout.size() > bytes || block.as_ptr().align_offset(placed.layout.align()) != 0 {
            return Err(OpenRefused::BlockTooSmall);
        }
        let (generation, before) = loop {
            let now = self.word.load(Ordering::SeqCst);
            match state_of(now) {
                UNOPENED | RELEASED => {
                    let generation = generation_of(now);
                    if self
                        .word
                        .compare_exchange(
                            now,
                            word(generation, OPENING),
                            Ordering::SeqCst,
                            Ordering::SeqCst,
                        )
                        .is_ok()
                    {
                        break (generation, now);
                    }
                }
                OPEN => return Err(OpenRefused::AlreadyOpen),
                // An opening or a release under way: what it leaves decides.
                _ => core::hint::spin_loop(),
            }
        };
        #[cfg(feature = "event-ring")]
        {
            let base = block.cast::<Slot>();
            if !zeroed {
                for at in 0..slots.log {
                    // SAFETY: the caller's: the block holds the log's slots from its aligned start.
                    unsafe { base.add(at).write(Slot::new()) };
                }
            }
            // SAFETY: the slots are laid, each an empty slot as all-zero bytes are, and the block
            // is the instruments' alone until the release, which no door outlives.
            let laid: &'static [Slot] =
                unsafe { core::slice::from_raw_parts(base.as_ptr(), slots.log) };
            let log = match EventLog::of_policy(laid, &SessionPolicy::defaults()) {
                Ok(log) => log,
                // Judged above, so not taken; the word goes back as it was all the same.
                Err(refused) => {
                    self.word.store(before, Ordering::SeqCst);
                    return Err(OpenRefused::Ring(refused));
                }
            };
            // SAFETY: the word is `OPENING`, set by this call: no door reads the log, no other
            // opening or release writes it.
            unsafe { (*self.log.get()).write(log) };
        }
        #[cfg(not(feature = "event-ring"))]
        let _ = (zeroed, before);
        #[cfg(feature = "clock-source")]
        {
            // SAFETY: the caller's: the registry's places lie inside the block, aligned, after the
            // log's slots.
            let base = unsafe { block.as_ptr().add(placed.clocks_at) }.cast::<ClockSlot>();
            // SAFETY: a place is one whatever the block held there, and they are the registry's
            // alone until the release takes them back, before the block can go.
            let places: &'static mut [ClockSlot] =
                unsafe { core::slice::from_raw_parts_mut(base, slots.clocks) };
            // None is held: the release before this opening took them back.
            drop(self.clocks.lend(places));
        }
        self.word.store(word(generation, OPEN), Ordering::SeqCst);
        Ok(Opened { generation })
    }

    /// Let the instruments go: the doors are refused from now on, the release waits until no door
    /// is in, the log is dropped and the registry's places are taken back, so the opener may free
    /// the block once what this returns has gone. Refused for a token not of the opening that holds
    /// them.
    pub fn release(&self, opened: Opened) -> Result<Released, ReleaseRefused> {
        self.release_pausing(opened, core::hint::spin_loop)
    }

    /// [`Self::release`], which does `pause` each time it finds a door in.
    #[inline(always)]
    fn release_pausing(
        &self,
        opened: Opened,
        mut pause: impl FnMut(),
    ) -> Result<Released, ReleaseRefused> {
        let generation = opened.generation;
        self.word
            .compare_exchange(
                word(generation, OPEN),
                word(generation, CLOSING),
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .map_err(|_| ReleaseRefused::NotTheOpener)?;
        while self.users.load(Ordering::SeqCst) != 0 {
            pause();
        }
        #[cfg(feature = "event-ring")]
        {
            // SAFETY: the word is `CLOSING`, set by this call, and no door is in: the log is
            // written and nothing reads it.
            unsafe { (*self.log.get()).assume_init_drop() };
        }
        let released = Released {
            #[cfg(feature = "clock-source")]
            clocks: self.clocks.take_back(),
        };
        let next = generation.wrapping_add(1) & (u32::MAX >> STATE_BITS);
        self.word.store(word(next, RELEASED), Ordering::SeqCst);
        Ok(released)
    }

    /// Enter open instruments for the length of a door's call, or the reason they are closed.
    pub fn enter(&self) -> Result<Entered<'_>, Closed> {
        loop {
            let now = self.word.load(Ordering::SeqCst);
            match state_of(now) {
                OPEN => {}
                RELEASED | CLOSING => return Err(Closed::Released),
                _ => return Err(Closed::NotOpen),
            }
            self.users.fetch_add(1, Ordering::SeqCst);
            if self.word.load(Ordering::SeqCst) == now {
                return Ok(Entered { owner: self });
            }
            // The word moved after it was read: out again, and judge the word as it is now.
            self.users.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// `each` handed the log of open instruments, or the reason they are closed.
    #[cfg(feature = "event-ring")]
    pub fn with_log<R>(&self, each: impl FnOnce(&EventLog<'static>) -> R) -> Result<R, Closed> {
        let entered = self.enter()?;
        Ok(each(entered.log()))
    }

    /// The registry of the clocks a program registers, which a node reads the time from: it holds
    /// no clock while the instruments are not open, and the system clock answers then.
    #[cfg(feature = "clock-source")]
    pub fn clocks(&self) -> &ClockRegistry<'static> {
        &self.clocks
    }

    /// `each` handed the registry of open instruments, to register in, remove from or report to,
    /// or the reason they are closed.
    #[cfg(feature = "clock-source")]
    pub fn with_clocks<R>(
        &self,
        each: impl FnOnce(&ClockRegistry<'static>) -> R,
    ) -> Result<R, Closed> {
        let _entered = self.enter()?;
        Ok(each(&self.clocks))
    }
}

impl Default for Instruments {
    fn default() -> Self {
        Self::new()
    }
}

/// The instruments of this process: the one owner every ABI linked into it opens, and the one an
/// ABI's region names when it opens them over its own block.
pub static PROCESS: Instruments = Instruments::new();

/// Where the process's instruments stand.
pub fn standing() -> Standing {
    PROCESS.standing()
}

/// Open the process's instruments over a block of the opener's ([`Instruments::open`]).
///
/// # Safety
/// As [`Instruments::open`].
pub unsafe fn open(
    block: NonNull<u8>,
    bytes: usize,
    zeroed: bool,
    slots: Slots,
) -> Result<Opened, OpenRefused> {
    // SAFETY: the caller's.
    unsafe { PROCESS.open(block, bytes, zeroed, slots) }
}

/// Let the process's instruments go ([`Instruments::release`]).
pub fn release(opened: Opened) -> Result<Released, ReleaseRefused> {
    PROCESS.release(opened)
}

/// `each` handed the process's log, or the reason it is closed ([`Instruments::with_log`]).
#[cfg(feature = "event-ring")]
pub fn with_log<R>(each: impl FnOnce(&EventLog<'static>) -> R) -> Result<R, Closed> {
    PROCESS.with_log(each)
}

/// The process's registry of clocks ([`Instruments::clocks`]).
#[cfg(feature = "clock-source")]
pub fn clocks() -> &'static ClockRegistry<'static> {
    PROCESS.clocks()
}

/// The time the process's nodes and doors read: its registry of clocks, and the system clock while
/// none is registered.
// Out of line: the registry is made the trait's object in this crate, so its readings are compiled
// once and not again in each crate that reads the time.
#[cfg(feature = "clock-source")]
#[inline(never)]
pub fn epoch() -> RegisteredOrSystem {
    RegisteredOrSystem::over(clocks())
}

/// `each` handed the process's registry of clocks, or the reason the instruments are closed
/// ([`Instruments::with_clocks`]).
#[cfg(feature = "clock-source")]
pub fn with_clocks<R>(each: impl FnOnce(&ClockRegistry<'static>) -> R) -> Result<R, Closed> {
    PROCESS.with_clocks(each)
}

/// The slots the process's runtime limits lend its instruments, taken from the snapshot the
/// program stated before its first object: an opening takes the process's runtime limits, so a
/// statement after it is refused.
pub fn slots_to_open() -> Slots {
    Slots::of(&wz_session_core::process_limits::snapshot::take())
}

/// The slots the process's runtime limits lend its instruments, read without taking them: what a
/// program sizes the memory it hands over by.
pub fn slots_held() -> Slots {
    Slots::of(&wz_session_core::process_limits::snapshot::held())
}

/// Open the process's instruments over a block of the system's fresh pages, which a host ABI with
/// no block of its own reserves them from: the rule of the process's block on a host, zero as the
/// system hands it. Open already is no refusal here: the opener uses them as they are, and the
/// pages it would have taken are not reserved, or given back. The instruments opened here are the
/// process's until it ends.
#[cfg(any(unix, windows))]
pub fn open_on_host_pages() -> Result<(), OpenRefused> {
    if PROCESS.standing() == Standing::Open {
        return Ok(());
    }
    let slots = slots_to_open();
    let layout = block_layout(slots).ok_or(OpenRefused::NoMemory)?;
    if layout.align() > wz_host_sync::pages::ALIGN {
        return Err(OpenRefused::BlockTooSmall);
    }
    let bytes = layout.size();
    let block = if bytes == 0 {
        // Nothing to lay: no page is reserved for no byte, and the opening is handed an address
        // aligned as the layout asks, through which nothing is read or written.
        NonNull::new(layout.align() as *mut u8).ok_or(OpenRefused::BlockTooSmall)?
    } else {
        wz_host_sync::pages::reserve(bytes).ok_or(OpenRefused::NoMemory)?
    };
    // SAFETY: the pages are this call's alone, of the layout's bytes, aligned to a page and zero
    // as the system hands them; opened, they are never given back.
    match unsafe { PROCESS.open(block, bytes, true, slots) } {
        // Never released: the token is let go with the instruments it opens kept.
        Ok(_opened) => Ok(()),
        Err(refused) => {
            if bytes != 0 {
                // SAFETY: `reserve` mapped `block` for these bytes and the refused opening did
                // not touch it.
                unsafe { wz_host_sync::pages::release(block, bytes) };
            }
            match refused {
                OpenRefused::AlreadyOpen => Ok(()),
                other => Err(other),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "clock-source")]
    use crate::clock_registry::{ClockCall, ReadCallback};
    #[cfg(feature = "clock-source")]
    use std::sync::atomic::AtomicBool;

    /// The slots of a log of `log` records and no clock.
    #[cfg(feature = "event-ring")]
    fn log_of(log: usize) -> Slots {
        Slots {
            log,
            #[cfg(feature = "clock-source")]
            clocks: 0,
        }
    }

    /// A block of the layout `slots` ask, every byte `fill`, leaked so it outlives the test.
    fn block(slots: Slots, fill: u8) -> (NonNull<u8>, usize) {
        let layout = block_layout(slots).expect("a layout");
        assert!(layout.align() <= core::mem::align_of::<u64>());
        let words = layout.size().div_ceil(8).max(1);
        let block: &'static mut [u64] = std::vec![u64::from_ne_bytes([fill; 8]); words].leak();
        (NonNull::from(block).cast::<u8>(), words * 8)
    }

    #[cfg(feature = "event-ring")]
    fn emit(owner: &Instruments, source: u16) -> Result<(), Closed> {
        owner.with_log(|log| {
            log.emit_at(1, source, 0, &[]);
        })
    }

    /// Before an opening the doors are refused as not open; open, they reach the log; released,
    /// they are refused as released, and the next opening opens again. Turned red by a door that
    /// reads the log of instruments not open, or a state that does not move.
    #[cfg(feature = "event-ring")]
    #[test]
    fn the_doors_are_refused_before_the_opening_and_after_the_release() {
        let owner = Instruments::new();
        assert_eq!(owner.standing(), Standing::Unopened);
        assert_eq!(emit(&owner, 1), Err(Closed::NotOpen));

        let (at, bytes) = block(log_of(4), 0);
        // SAFETY: the leaked block is the test's alone and zero.
        let opened = unsafe { owner.open(at, bytes, true, log_of(4)) }.expect("open");
        assert_eq!(owner.standing(), Standing::Open);
        assert_eq!(emit(&owner, 1), Ok(()));
        assert_eq!(owner.with_log(|log| log.capacity()), Ok(4));

        let _ = owner.release(opened).expect("the opener releases");
        assert_eq!(owner.standing(), Standing::Released);
        assert_eq!(emit(&owner, 1), Err(Closed::Released));

        let (at, bytes) = block(log_of(2), 0);
        // SAFETY: as above.
        let again = unsafe { owner.open(at, bytes, true, log_of(2)) }.expect("opens again");
        assert_eq!(owner.with_log(|log| log.capacity()), Ok(2));
        assert_eq!(
            owner.with_log(|log| log.observer().stored()),
            Ok(0),
            "a new opening's log is a new one"
        );
        let _ = owner.release(again).expect("release");
    }

    /// A second opening, as a second ABI of the process makes, finds the instruments open and
    /// leaves them and its own block as they are; only the first opening's token releases them,
    /// and a token of an earlier opening releases none after them. Turned red by an opening that
    /// writes over open instruments or a release that takes any token.
    #[cfg(feature = "event-ring")]
    #[test]
    fn a_second_opening_uses_the_open_instruments_and_releases_nothing() {
        let owner = Instruments::new();
        let (first, first_bytes) = block(log_of(4), 0);
        // SAFETY: the leaked block is the test's alone and zero.
        let opened = unsafe { owner.open(first, first_bytes, true, log_of(4)) }.expect("open");
        assert_eq!(emit(&owner, 7), Ok(()));

        let (second, second_bytes) = block(log_of(2), u8::MAX);
        // SAFETY: as above, not zero.
        let refused = unsafe { owner.open(second, second_bytes, false, log_of(2)) };
        assert!(matches!(refused, Err(OpenRefused::AlreadyOpen)));
        // SAFETY: the block is the test's and was not handed over.
        let untouched = unsafe { core::slice::from_raw_parts(second.as_ptr(), second_bytes) };
        assert!(untouched.iter().all(|byte| *byte == u8::MAX));
        assert_eq!(owner.with_log(|log| log.capacity()), Ok(4));
        assert_eq!(owner.with_log(|log| log.observer().stored()), Ok(1));

        let stale = Opened {
            generation: opened.generation.wrapping_add(1),
        };
        assert_eq!(
            owner.release(stale).err(),
            Some(ReleaseRefused::NotTheOpener)
        );
        assert_eq!(owner.standing(), Standing::Open);
        let old = Opened {
            generation: opened.generation,
        };
        let _ = owner.release(opened).expect("the opener releases");
        let (third, third_bytes) = block(log_of(4), 0);
        // SAFETY: as above.
        let reopened =
            unsafe { owner.open(third, third_bytes, true, log_of(4)) }.expect("opens again");
        assert_eq!(owner.release(old).err(), Some(ReleaseRefused::NotTheOpener));
        assert_eq!(owner.standing(), Standing::Open);
        let _ = owner.release(reopened).expect("release");
    }

    /// An opening lays empty slots over memory not said to be zero, so its log reads nothing it
    /// did not write; and a block short of the slots, no slot or more than a ring holds are
    /// refused by name, the instruments not opened. Turned red by slots left as the block held
    /// them, or a refusal that opens.
    #[cfg(feature = "event-ring")]
    #[test]
    fn an_opening_lays_empty_slots_and_refuses_what_cannot_be_a_ring() {
        use wz_session_core::event_ring::Read;
        let owner = Instruments::new();
        let layout = block_layout(log_of(3)).expect("three slots");
        let (short, _) = block(log_of(3), u8::MAX);
        // SAFETY: the leaked block is the test's alone.
        let refused = unsafe { owner.open(short, layout.size() - 1, false, log_of(3)) };
        assert!(matches!(refused, Err(OpenRefused::BlockTooSmall)));
        // SAFETY: as above.
        let refused = unsafe { owner.open(short, 8, false, log_of(0)) };
        assert!(matches!(
            refused,
            Err(OpenRefused::Ring(RingRefused::NoSlot))
        ));
        // SAFETY: as above.
        let refused = unsafe { owner.open(short, usize::MAX, false, log_of(MAX_SLOTS + 1)) };
        assert!(matches!(
            refused,
            Err(OpenRefused::Ring(RingRefused::PastMaxSlots))
        ));
        assert_eq!(owner.standing(), Standing::Unopened);

        let (at, bytes) = block(log_of(3), u8::MAX);
        // SAFETY: the leaked block is the test's alone, aligned to a word and not zero.
        let opened = unsafe { owner.open(at, bytes, false, log_of(3)) }.expect("open");
        assert_eq!(
            owner.with_log(|log| log.observer().reader().poll()),
            Ok(Read::Empty)
        );
        let _ = owner.release(opened).expect("release");
    }

    /// A release waits for the door that is in, and the door reads the log whole until it is out;
    /// a door that comes meanwhile is refused. Turned red by a release that does not wait for the
    /// doors, which drops the log under one.
    #[cfg(feature = "event-ring")]
    #[test]
    fn a_release_waits_for_the_door_that_is_in() {
        let owner = Instruments::new();
        let (at, bytes) = block(log_of(4), 0);
        // SAFETY: the leaked block is the test's alone and zero.
        let opened = unsafe { owner.open(at, bytes, true, log_of(4)) }.expect("open");
        let mut entered = Some(owner.enter().expect("open"));
        let mut waits = 0;
        let _ = owner
            .release_pausing(opened, || {
                waits += 1;
                let door = entered.take().expect("the release waits for no door");
                assert_eq!(door.log().capacity(), 4);
                assert_eq!(owner.enter().err(), Some(Closed::Released));
            })
            .expect("the opener releases");
        assert_eq!(waits, 1, "a door was in");
        assert_eq!(owner.standing(), Standing::Released);
    }

    /// The slots of `clocks` places and a log of one record where the build has one.
    #[cfg(feature = "clock-source")]
    fn clocks_of(clocks: usize) -> Slots {
        Slots {
            #[cfg(feature = "event-ring")]
            log: 1,
            clocks,
        }
    }

    /// What the test's clock reads, whether a reading is inside it, and how it was let go of.
    #[cfg(feature = "clock-source")]
    struct Dial {
        secs: u64,
        reading: AtomicBool,
        drops: AtomicU32,
        dropped_inside_a_reading: AtomicBool,
    }

    #[cfg(feature = "clock-source")]
    unsafe extern "C" fn read_dial(
        secs: *mut u64,
        nanos: *mut u32,
        context: *mut core::ffi::c_void,
    ) -> i8 {
        // SAFETY: the context is a leaked `Dial`, and the outputs are the reader's locals.
        unsafe {
            let dial = &*(context as *const Dial);
            dial.reading.store(true, Ordering::SeqCst);
            // Where the checker may run another thread, inside the reading.
            wz_host_sync::model::switch_point();
            *secs = dial.secs;
            *nanos = 0;
            dial.reading.store(false, Ordering::SeqCst);
        }
        0
    }

    #[cfg(feature = "clock-source")]
    unsafe extern "C" fn drop_dial(context: *mut core::ffi::c_void) {
        // SAFETY: the context is a leaked `Dial`.
        let dial = unsafe { &*(context as *const Dial) };
        dial.dropped_inside_a_reading
            .fetch_or(dial.reading.load(Ordering::SeqCst), Ordering::SeqCst);
        dial.drops.fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(feature = "clock-source")]
    impl Dial {
        /// A clock reading `secs`.
        fn at(secs: u64) -> &'static Self {
            Box::leak(Box::new(Self {
                secs,
                reading: AtomicBool::new(false),
                drops: AtomicU32::new(0),
                dropped_inside_a_reading: AtomicBool::new(false),
            }))
        }

        fn source(&'static self) -> ReadCallback {
            // SAFETY: the read and the drop are safe from any thread, and the leaked context
            // outlives them.
            unsafe {
                ReadCallback::new(
                    ClockCall::ContextLast(read_dial),
                    Some(drop_dial),
                    (self as *const Self).cast_mut().cast(),
                )
            }
        }

        fn drops(&self) -> u32 {
            self.drops.load(Ordering::SeqCst)
        }
    }

    /// The doors that change the registry are refused by name before the opening and after the
    /// release, when the registry holds no clock and the system clock answers a node; open, it
    /// holds as many clocks as the places laid, and a new opening's registry starts empty. What a
    /// release let go of is dropped as its caller lets it go, and not before. Turned red by a
    /// registration that lands outside an opening, or a clock kept past the release.
    #[cfg(feature = "clock-source")]
    #[test]
    fn the_clock_doors_are_refused_before_the_opening_and_after_the_release() {
        use crate::clock_registry::{NotRegistered, RegisteredOrSystem};
        use wz_session_core::epoch::EpochSource;
        let owner: &'static Instruments = Box::leak(Box::new(Instruments::new()));
        let dial = Dial::at(4_000_000_000);
        assert_eq!(
            owner
                .with_clocks(|clocks| clocks.register(dial.source()).is_ok())
                .err(),
            Some(Closed::NotOpen)
        );
        let node = RegisteredOrSystem::over(owner.clocks());
        assert!(node
            .try_since_epoch()
            .is_ok_and(|now| now.secs < 4_000_000_000));

        let (at, bytes) = block(clocks_of(2), u8::MAX);
        // SAFETY: the leaked block is the test's alone, not zero.
        let opened = unsafe { owner.open(at, bytes, false, clocks_of(2)) }.expect("open");
        assert!(
            owner.clocks().is_empty(),
            "places laid empty over a used block"
        );
        let first = owner
            .with_clocks(|clocks| clocks.register(dial.source()))
            .expect("open")
            .expect("room");
        assert_eq!(
            node.try_since_epoch().map(|now| now.secs),
            Ok(4_000_000_000)
        );
        assert!(owner
            .with_clocks(|clocks| clocks.register(dial.source()))
            .is_ok_and(|registered| registered.is_ok()));
        assert_eq!(
            owner.with_clocks(|clocks| clocks.register(dial.source()).is_ok()),
            Ok(false),
            "two places"
        );
        let refused = dial.drops();

        let released = owner.release(opened).expect("the opener releases");
        assert_eq!(dial.drops(), refused, "the caller lets go of them");
        drop(released);
        assert_eq!(dial.drops(), refused + 2);
        assert_eq!(
            owner
                .with_clocks(|clocks| clocks.unregister(first).is_ok())
                .err(),
            Some(Closed::Released)
        );
        assert!(owner.clocks().is_empty(), "the clocks went with the places");
        assert!(node
            .try_since_epoch()
            .is_ok_and(|now| now.secs < 4_000_000_000));

        let (at, bytes) = block(clocks_of(1), 0);
        // SAFETY: as above, zero.
        let again = unsafe { owner.open(at, bytes, true, clocks_of(1)) }.expect("opens again");
        assert!(
            owner.clocks().is_empty(),
            "a new opening's registry is a new one"
        );
        assert!(
            matches!(
                owner.with_clocks(|clocks| clocks.unregister(first)),
                Ok(Err(NotRegistered))
            ),
            "a handle of the earlier opening names no clock"
        );
        let _ = owner.release(again).expect("release");
    }

    /// A release beside a reading that calls a program's clock does not wait for it, and the
    /// clock is let go of once, after the reading, whichever of the two ends last: under every
    /// schedule of the two, the block overwritten as soon as the release's caller may free it.
    /// Turned red by a clock dropped under a reading, one dropped by both or neither, or a reading
    /// that goes back into the block.
    #[cfg(feature = "clock-source")]
    #[test]
    fn a_release_beside_a_reading_leaves_the_clock_to_the_last_of_them() {
        use crate::clock_registry::RegisteredOrSystem;
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        use wz_host_sync::model::{check, scope};
        use wz_session_core::epoch::EpochSource;
        let met = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&met);
        check(move || {
            let owner: &'static Instruments = Box::leak(Box::new(Instruments::new()));
            let (at, bytes) = block(clocks_of(1), 0);
            // SAFETY: the leaked block is the run's alone and zero.
            let opened = unsafe { owner.open(at, bytes, true, clocks_of(1)) }.expect("open");
            let dial = Dial::at(4_100_000_000);
            owner
                .with_clocks(|clocks| clocks.register(dial.source()))
                .expect("open")
                .expect("room");
            scope(|scope| {
                let reading = scope.spawn(|| {
                    RegisteredOrSystem::over(owner.clocks())
                        .try_since_epoch()
                        .is_ok()
                });
                let _ = owner.release(opened).expect("the opener releases");
                // SAFETY: the block is the test's again, as an opener's that frees it.
                unsafe { core::ptr::write_bytes(at.as_ptr(), 0xff, bytes) };
                counted.fetch_add(usize::from(dial.drops() == 0), Ordering::SeqCst);
                assert!(reading.join(), "the program's clock or the system's");
            });
            assert_eq!(dial.drops(), 1, "let go of once");
            assert!(!dial.dropped_inside_a_reading.load(Ordering::SeqCst));
            assert!(owner.clocks().is_empty());
        });
        assert!(
            met.load(Ordering::SeqCst) > 0,
            "CONTROL: no schedule released inside a reading"
        );
    }

    /// A clock may take its own registration back from inside its read, and let the instruments
    /// go: neither waits for the read it is made from, and the clock is dropped after it. Turned
    /// red by a removal that waits for every reading, or that drops the clock being read.
    #[cfg(feature = "clock-source")]
    #[test]
    fn a_clock_unregisters_itself_from_inside_its_read() {
        use crate::clock_registry::{RegisteredOrSystem, SourceId};
        use wz_session_core::epoch::EpochSource;
        struct Leaves {
            owner: &'static Instruments,
            handle: AtomicU32,
            left: AtomicBool,
            drops: AtomicU32,
        }
        unsafe extern "C" fn leave(
            secs: *mut u64,
            nanos: *mut u32,
            context: *mut core::ffi::c_void,
        ) -> i8 {
            // SAFETY: the context is a leaked `Leaves`, and the outputs are the reader's locals.
            unsafe {
                let this = &*(context as *const Leaves);
                let own = SourceId::from_raw(this.handle.load(Ordering::SeqCst));
                let left = this
                    .owner
                    .with_clocks(|clocks| clocks.unregister(own))
                    .is_ok_and(|removed| removed.is_ok_and(|let_go| let_go.is_none()));
                let kept = this.drops.load(Ordering::SeqCst) == 0;
                this.left.store(left && kept, Ordering::SeqCst);
                *secs = 4_200_000_000;
                *nanos = 0;
            }
            0
        }
        unsafe extern "C" fn left(context: *mut core::ffi::c_void) {
            // SAFETY: the context is a leaked `Leaves`.
            let this = unsafe { &*(context as *const Leaves) };
            this.drops.fetch_add(1, Ordering::SeqCst);
        }
        wz_host_sync::model::check(|| {
            let owner: &'static Instruments = Box::leak(Box::new(Instruments::new()));
            let (at, bytes) = block(clocks_of(1), 0);
            // SAFETY: the leaked block is the run's alone and zero.
            let opened = unsafe { owner.open(at, bytes, true, clocks_of(1)) }.expect("open");
            let leaves: &'static Leaves = Box::leak(Box::new(Leaves {
                owner,
                handle: AtomicU32::new(0),
                left: AtomicBool::new(false),
                drops: AtomicU32::new(0),
            }));
            // SAFETY: the read is safe from any thread, and the leaked context outlives it.
            let source = unsafe {
                ReadCallback::new(
                    ClockCall::ContextLast(leave),
                    Some(left),
                    (leaves as *const Leaves).cast_mut().cast(),
                )
            };
            let id = owner
                .with_clocks(|clocks| clocks.register(source))
                .expect("open")
                .expect("room");
            leaves.handle.store(id.into_raw(), Ordering::SeqCst);
            let read = RegisteredOrSystem::over(owner.clocks()).try_since_epoch();
            assert_eq!(read.map(|now| now.secs), Ok(4_200_000_000));
            assert!(leaves.left.load(Ordering::SeqCst), "held until it returned");
            assert_eq!(leaves.drops.load(Ordering::SeqCst), 1, "dropped after");
            assert!(owner.clocks().is_empty());
            let _ = owner.release(opened).expect("the opener releases");
            assert_eq!(leaves.drops.load(Ordering::SeqCst), 1, "and once");
        });
    }

    /// The registry's places lie after the log's slots in one block, each aligned as it asks.
    /// Turned red by places laid over the log.
    #[cfg(all(feature = "event-ring", feature = "clock-source"))]
    #[test]
    fn the_clocks_lie_after_the_log_in_one_block() {
        let slots = Slots { log: 3, clocks: 2 };
        let placed = placed(slots).expect("a layout");
        let log = Layout::array::<Slot>(3).expect("the log");
        let clocks = Layout::array::<ClockSlot>(2).expect("the places");
        assert!(placed.clocks_at >= log.size());
        assert_eq!(placed.clocks_at % clocks.align(), 0);
        assert_eq!(placed.layout.size(), placed.clocks_at + clocks.size());
    }
}
