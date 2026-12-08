// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The process's instruments: the event log every C ABI's doors write and read, owned by one
//! object of the process that opens when an ABI's first object reserves the process's block and
//! carves the log's slots from it, and lets go when that ABI gives the block back.
//!
//! The doors hold no handle of it: the instruments are the process's, so one `static` names their
//! owner, and its state is explicit. It is one of three: not yet opened, open, or released. A
//! door is refused by name in the first and the last ([`Closed`]), and nothing reaches the block
//! but through the owner while it is open.
//!
//! # Opening and letting go
//!
//! The opener hands the owner a block of the bytes [`block_layout`] asks for the slots the
//! process's runtime limits lend the log (`EVENT_RING_SLOTS`, read from the snapshot the program
//! stated before its first object), and gets a token of that opening ([`Opened`]). Only the
//! token releases the instruments, so an ABI releases only what it opened: two ABIs linked into one
//! process share the owner, and the second to open finds it open and uses it
//! ([`OpenRefused::AlreadyOpen`]), its block left untouched. After a release the next opening
//! opens again, under a new generation.
//!
//! # Readers never see a block let go
//!
//! A door enters the owner for the length of one call ([`with_log`]). It counts itself in, then
//! reads the state word again: if the word moved (a release began, or a release and a new opening
//! came and went) it counts itself out and looks again. A release moves the word first, then waits
//! until no door is in, and only then drops the log and marks the instruments released: its caller
//! frees the block after that. Both sides use sequentially consistent operations, so of a door
//! counting itself in and a release moving the word at once, one sees the other.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};

use wz_session_core::event_ring::{RingRefused, MAX_SLOTS};
use wz_session_core::policy::SessionPolicy;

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
    /// The block is not aligned to a slot, or is shorter than the slots asked.
    BlockTooSmall,
    /// The slots cannot be a ring ([`EventRing::new`](wz_session_core::event_ring::EventRing::new)).
    Ring(RingRefused),
    /// The memory the opener reserves from has none to give.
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

/// The layout of the block the log of `slots` records lies in: `None` for none, or past what an
/// address space holds.
pub fn block_layout(slots: usize) -> Option<Layout> {
    Layout::array::<Slot>(slots)
        .ok()
        .filter(|layout| layout.size() != 0)
}

/// The owner of the instruments: a state word, the count of doors in, and the log, written only
/// while no door can be in.
pub struct Instruments {
    word: AtomicU32,
    users: AtomicU32,
    log: UnsafeCell<MaybeUninit<EventLog<'static>>>,
}

// SAFETY: the log is written only by an opening between `OPENING` and `OPEN` and dropped only by a
// release between `CLOSING` and `RELEASED`, each the one thread that moved the word there; doors
// read it only while the word is `OPEN` and they are counted in, which a release waits out.
unsafe impl Sync for Instruments {}

/// A door's entry into open instruments, which keeps a release waiting until it is dropped.
pub struct Entered<'a> {
    owner: &'a Instruments,
}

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
            log: UnsafeCell::new(MaybeUninit::uninit()),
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

    /// Open the instruments over `bytes` bytes at `block`: their log of `slots` records, its slots
    /// laid over the block (written empty unless `zeroed` says the block is zero already).
    /// Refused, the block untouched, when they are open already, the block is short of the
    /// slots, or the slots cannot be a ring.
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
        slots: usize,
    ) -> Result<Opened, OpenRefused> {
        if slots == 0 {
            return Err(OpenRefused::Ring(RingRefused::NoSlot));
        }
        if slots > MAX_SLOTS {
            return Err(OpenRefused::Ring(RingRefused::PastMaxSlots));
        }
        let base = block.cast::<Slot>();
        let layout = block_layout(slots).ok_or(OpenRefused::BlockTooSmall)?;
        if layout.size() > bytes || !base.as_ptr().is_aligned() {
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
        if !zeroed {
            for at in 0..slots {
                // SAFETY: the caller's: the block holds `slots` slots from an aligned `base`.
                unsafe { base.add(at).write(Slot::new()) };
            }
        }
        // SAFETY: the slots are laid, each an empty slot as all-zero bytes are, and the block is
        // the instruments' alone until the release, which no door outlives.
        let laid: &'static [Slot] = unsafe { core::slice::from_raw_parts(base.as_ptr(), slots) };
        let log = match EventLog::of_policy(laid, &SessionPolicy::defaults()) {
            Ok(log) => log,
            // Judged above, so not taken; the word goes back as it was all the same.
            Err(refused) => {
                self.word.store(before, Ordering::SeqCst);
                return Err(OpenRefused::Ring(refused));
            }
        };
        // SAFETY: the word is `OPENING`, set by this call: no door reads the log, no other opening
        // or release writes it.
        unsafe { (*self.log.get()).write(log) };
        self.word.store(word(generation, OPEN), Ordering::SeqCst);
        Ok(Opened { generation })
    }

    /// Let the instruments go: the doors are refused from now on, the release waits until no door
    /// is in, and the log is dropped, so the opener may free the block when this returns. Refused
    /// for a token not of the opening that holds them.
    pub fn release(&self, opened: Opened) -> Result<(), ReleaseRefused> {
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
            core::hint::spin_loop();
        }
        // SAFETY: the word is `CLOSING`, set by this call, and no door is in: the log is written
        // and nothing reads it.
        unsafe { (*self.log.get()).assume_init_drop() };
        let next = generation.wrapping_add(1) & (u32::MAX >> STATE_BITS);
        self.word.store(word(next, RELEASED), Ordering::SeqCst);
        Ok(())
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
    pub fn with_log<R>(&self, each: impl FnOnce(&EventLog<'static>) -> R) -> Result<R, Closed> {
        let entered = self.enter()?;
        Ok(each(entered.log()))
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
    slots: usize,
) -> Result<Opened, OpenRefused> {
    // SAFETY: the caller's.
    unsafe { PROCESS.open(block, bytes, zeroed, slots) }
}

/// Let the process's instruments go ([`Instruments::release`]).
pub fn release(opened: Opened) -> Result<(), ReleaseRefused> {
    PROCESS.release(opened)
}

/// `each` handed the process's log, or the reason it is closed ([`Instruments::with_log`]).
pub fn with_log<R>(each: impl FnOnce(&EventLog<'static>) -> R) -> Result<R, Closed> {
    PROCESS.with_log(each)
}

/// The slots the process's runtime limits lend its log, taken from the snapshot the program
/// stated before its first object: an opening takes the process's runtime limits, so a statement
/// after it is refused.
pub fn slots_to_open() -> usize {
    wz_session_core::process_limits::snapshot::take().event_ring_slots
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
    let layout = block_layout(slots).ok_or(OpenRefused::Ring(RingRefused::NoSlot))?;
    if layout.align() > wz_host_sync::pages::ALIGN {
        return Err(OpenRefused::BlockTooSmall);
    }
    let block = wz_host_sync::pages::reserve(layout.size()).ok_or(OpenRefused::NoMemory)?;
    // SAFETY: the pages are this call's alone, of the layout's bytes, aligned to a page and zero
    // as the system hands them; opened, they are never given back.
    match unsafe { PROCESS.open(block, layout.size(), true, slots) } {
        // Never released: the token is let go with the instruments it opens kept.
        Ok(_opened) => Ok(()),
        Err(refused) => {
            // SAFETY: `reserve` mapped `block` for these bytes and the refused opening did not
            // touch it.
            unsafe { wz_host_sync::pages::release(block, layout.size()) };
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
    use std::sync::atomic::AtomicBool;
    use wz_session_core::event_ring::Read;

    /// A block of `slots` empty slots, zero as fresh pages are, leaked so it outlives the test.
    fn zeroed(slots: usize) -> (NonNull<u8>, usize) {
        let block: &'static mut [Slot] = (0..slots).map(|_| Slot::new()).collect::<Vec<_>>().leak();
        let bytes = core::mem::size_of_val(block);
        (NonNull::from(block).cast::<u8>(), bytes)
    }

    /// A block of `words` words of all-one bits, aligned to a slot: memory a program used before.
    fn dirty(words: usize) -> (NonNull<u8>, usize) {
        let block: &'static mut [u64] = std::vec![u64::MAX; words].leak();
        let bytes = core::mem::size_of_val(block);
        (NonNull::from(block).cast::<u8>(), bytes)
    }

    fn emit(owner: &Instruments, source: u16) -> Result<(), Closed> {
        owner.with_log(|log| {
            log.emit_at(1, source, 0, &[]);
        })
    }

    /// Before an opening the doors are refused as not open; open, they reach the log; released,
    /// they are refused as released, and the next opening opens again. Turned red by a door that
    /// reads the log of instruments not open, or a state that does not move.
    #[test]
    fn the_doors_are_refused_before_the_opening_and_after_the_release() {
        let owner = Instruments::new();
        assert_eq!(owner.standing(), Standing::Unopened);
        assert_eq!(emit(&owner, 1), Err(Closed::NotOpen));

        let (block, bytes) = zeroed(4);
        // SAFETY: the leaked block is the test's alone and zero.
        let opened = unsafe { owner.open(block, bytes, true, 4) }.expect("open");
        assert_eq!(owner.standing(), Standing::Open);
        assert_eq!(emit(&owner, 1), Ok(()));
        assert_eq!(owner.with_log(|log| log.capacity()), Ok(4));

        owner.release(opened).expect("the opener releases");
        assert_eq!(owner.standing(), Standing::Released);
        assert_eq!(emit(&owner, 1), Err(Closed::Released));

        let (block, bytes) = zeroed(2);
        // SAFETY: as above.
        let again = unsafe { owner.open(block, bytes, true, 2) }.expect("opens again");
        assert_eq!(owner.with_log(|log| log.capacity()), Ok(2));
        assert_eq!(
            owner.with_log(|log| log.observer().stored()),
            Ok(0),
            "a new opening's log is a new one"
        );
        owner.release(again).expect("release");
    }

    /// A second opening, as a second ABI of the process makes, finds the instruments open and
    /// leaves them and its own block as they are; only the first opening's token releases them,
    /// and a token of an earlier opening releases none after them. Turned red by an opening that
    /// writes over open instruments or a release that takes any token.
    #[test]
    fn a_second_opening_uses_the_open_instruments_and_releases_nothing() {
        let owner = Instruments::new();
        let (first, first_bytes) = zeroed(4);
        // SAFETY: the leaked block is the test's alone and zero.
        let opened = unsafe { owner.open(first, first_bytes, true, 4) }.expect("open");
        assert_eq!(emit(&owner, 7), Ok(()));

        let (second, second_bytes) = dirty(64);
        // SAFETY: as above, not zero.
        let refused = unsafe { owner.open(second, second_bytes, false, 2) };
        assert!(matches!(refused, Err(OpenRefused::AlreadyOpen)));
        // SAFETY: the block is the test's and was not handed over.
        let untouched = unsafe { core::slice::from_raw_parts(second.as_ptr(), second_bytes) };
        assert!(untouched.iter().all(|byte| *byte == u8::MAX));
        assert_eq!(owner.with_log(|log| log.capacity()), Ok(4));
        assert_eq!(owner.with_log(|log| log.observer().stored()), Ok(1));

        let stale = Opened {
            generation: opened.generation.wrapping_add(1),
        };
        assert_eq!(owner.release(stale), Err(ReleaseRefused::NotTheOpener));
        assert_eq!(owner.standing(), Standing::Open);
        let old = Opened {
            generation: opened.generation,
        };
        owner.release(opened).expect("the opener releases");
        let (third, third_bytes) = zeroed(4);
        // SAFETY: as above.
        let reopened = unsafe { owner.open(third, third_bytes, true, 4) }.expect("opens again");
        assert_eq!(owner.release(old), Err(ReleaseRefused::NotTheOpener));
        assert_eq!(owner.standing(), Standing::Open);
        owner.release(reopened).expect("release");
    }

    /// An opening lays empty slots over memory not said to be zero, so its log reads nothing it
    /// did not write; and a block short of the slots, no slot or more than a ring holds are
    /// refused by name, the instruments not opened. Turned red by slots left as the block held
    /// them, or a refusal that opens.
    #[test]
    fn an_opening_lays_empty_slots_and_refuses_what_cannot_be_a_ring() {
        let owner = Instruments::new();
        let layout = block_layout(3).expect("three slots");
        let (short, _) = dirty(1);
        // SAFETY: the leaked block is the test's alone.
        let refused = unsafe { owner.open(short, layout.size() - 1, false, 3) };
        assert!(matches!(refused, Err(OpenRefused::BlockTooSmall)));
        // SAFETY: as above.
        let refused = unsafe { owner.open(short, 8, false, 0) };
        assert!(matches!(
            refused,
            Err(OpenRefused::Ring(RingRefused::NoSlot))
        ));
        // SAFETY: as above.
        let refused = unsafe { owner.open(short, usize::MAX, false, MAX_SLOTS + 1) };
        assert!(matches!(
            refused,
            Err(OpenRefused::Ring(RingRefused::PastMaxSlots))
        ));
        assert_eq!(owner.standing(), Standing::Unopened);

        let (block, bytes) = dirty(layout.size().div_ceil(8));
        // SAFETY: the leaked block is the test's alone, aligned to a word and not zero.
        let opened = unsafe { owner.open(block, bytes, false, 3) }.expect("open");
        assert_eq!(
            owner.with_log(|log| log.observer().reader().poll()),
            Ok(Read::Empty)
        );
        owner.release(opened).expect("release");
    }

    /// A release waits for the door that is in, and the door reads the log whole until it is out;
    /// after it the door is refused. Turned red by a release that drops the log under a door.
    #[test]
    fn a_release_waits_for_the_door_that_is_in() {
        let owner = Instruments::new();
        let (block, bytes) = zeroed(4);
        // SAFETY: the leaked block is the test's alone and zero.
        let opened = unsafe { owner.open(block, bytes, true, 4) }.expect("open");
        let released = AtomicBool::new(false);
        let entered = owner.enter().expect("open");
        std::thread::scope(|scope| {
            scope.spawn(|| {
                owner.release(opened).expect("the opener releases");
                released.store(true, Ordering::SeqCst);
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!released.load(Ordering::SeqCst), "a door is in");
            assert_eq!(entered.log().capacity(), 4);
            assert_eq!(owner.enter().err(), Some(Closed::Released));
            drop(entered);
        });
        assert!(released.load(Ordering::SeqCst));
        assert_eq!(owner.standing(), Standing::Released);
    }
}
