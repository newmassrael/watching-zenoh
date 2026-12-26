// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a test's payload blocks come from: the memory of the ABI under test, none, or an arena of
//! the test's own. A test that took every block of an arena other tests take from meanwhile, to be
//! refused one, would refuse theirs too; each thread states its own here, and a memory
//! ([`PayloadMemory`](super::PayloadMemory)) asks [`taken`] first in a test build.

use core::cell::{Cell, RefCell};
use core::ptr::NonNull;

use super::{PayloadArena, HEAD};

#[derive(Clone, Copy)]
enum Blocks {
    /// The ABI's own memory, which every test takes from.
    Memory,
    /// None: every take is refused, as a memory with none free refuses it.
    Refused,
    /// An arena of the test's own ([`blocks_of_an_arena`]).
    Arena,
}

/// An arena of a test's own and the span of the heap it lies over.
struct OwnArena {
    arena: PayloadArena,
    span: NonNull<u8>,
    layout: core::alloc::Layout,
}

std::thread_local! {
    static BLOCKS: Cell<Blocks> = const { Cell::new(Blocks::Memory) };
    static ARENA: RefCell<Option<OwnArena>> = const { RefCell::new(None) };
}

fn with_blocks<R>(from: Blocks, f: impl FnOnce() -> R) -> R {
    BLOCKS.set(from);
    let out = f();
    BLOCKS.set(Blocks::Memory);
    out
}

/// Run `f` with every payload block this thread asks for refused.
pub fn blocks_refused<R>(f: impl FnOnce() -> R) -> R {
    with_blocks(Blocks::Refused, f)
}

/// Run `f` with this thread's payload blocks taken from an arena of its own over `bytes` bytes,
/// handed the room of the largest block it holds: what `f` takes and is refused does not hang on
/// what the tests beside it hold of an arena they share. Every block `f` took is given back when it
/// returns, or this panics.
///
/// # Panics
/// Where `bytes` hold no arena, or a block of it is still held.
pub fn blocks_of_an_arena(bytes: usize, f: impl FnOnce(usize)) {
    let own = laid(bytes);
    let area = own.as_ref().map_or(0, |own| own.arena.area_bytes());
    assert!(area > HEAD, "{bytes} bytes hold an arena of a block");
    ARENA.set(own);
    with_blocks(Blocks::Arena, || f(area.saturating_sub(HEAD)));
    if let Some(own) = ARENA.take() {
        assert_eq!(
            own.arena.free_bytes(),
            own.arena.area_bytes(),
            "every block given back"
        );
        // SAFETY: the span `laid` took, which the arena, read for the last time just now, was the
        // one to reach.
        unsafe { std::alloc::dealloc(own.span.as_ptr(), own.layout) };
    }
}

/// An arena over `bytes` bytes of the heap, its control at their start, or `None` where they hold
/// none.
fn laid(bytes: usize) -> Option<OwnArena> {
    let control = PayloadArena::control_bytes(bytes);
    let area = bytes.checked_sub(control)?;
    let layout = core::alloc::Layout::from_size_align(bytes, 16).ok()?;
    // SAFETY: a layout of some bytes, as they hold the control.
    let Some(span) = NonNull::new(unsafe { std::alloc::alloc(layout) }) else {
        std::alloc::handle_alloc_error(layout);
    };
    // SAFETY: the span is this arena's alone until its owner gives it back after the arena: its
    // control at its start, its blocks after it.
    let Some(arena) = (unsafe { PayloadArena::new(span, span.add(control), area) }) else {
        // SAFETY: the span taken just now, which no arena holds.
        unsafe { std::alloc::dealloc(span.as_ptr(), layout) };
        return None;
    };
    Some(OwnArena {
        arena,
        span,
        layout,
    })
}

/// The answer to a take of `bytes` bytes marked `kind` where this thread states where its blocks
/// come from; `None` where they are the memory's own.
#[allow(clippy::option_option)]
pub fn taken(bytes: usize, kind: usize) -> Option<Option<NonNull<u8>>> {
    match BLOCKS.get() {
        Blocks::Memory => None,
        Blocks::Refused => Some(None),
        Blocks::Arena => Some(ARENA.with_borrow_mut(|own| {
            let (at, _) = own.as_mut()?.arena.take_holding(bytes, kind)?;
            Some(at)
        })),
    }
}

/// Give `at` back to this thread's own arena; `false` when it lies in none.
///
/// # Safety
/// A place of the arena is a block it handed out, given back once.
pub unsafe fn given_back(at: NonNull<u8>) -> bool {
    ARENA.with_borrow_mut(|own| match own.as_mut() {
        // SAFETY: the caller's.
        Some(own) if own.arena.holds(at) => unsafe { own.arena.give(at) }.is_some(),
        _ => false,
    })
}

/// The free bytes of this thread's own arena ([`blocks_of_an_arena`]); 0 with none.
pub fn arena_free_bytes() -> usize {
    ARENA.with_borrow(|own| own.as_ref().map_or(0, |own| own.arena.free_bytes()))
}

/// The bytes of the largest free block of this thread's own arena; 0 with none.
pub fn arena_largest_free() -> usize {
    ARENA.with_borrow_mut(|own| own.as_mut().map_or(0, |own| own.arena.largest_free()))
}

/// The memory of this crate's own tests: one arena its threads share, laid at the first take.
#[cfg(test)]
pub(crate) enum TestMemory {}

#[cfg(test)]
struct Shared(Option<OwnArena>);

// SAFETY: the arena and its span are reached under the lock alone.
#[cfg(test)]
unsafe impl Send for Shared {}

#[cfg(test)]
static SHARED: std::sync::Mutex<Shared> = std::sync::Mutex::new(Shared(None));

/// The shared arena, whoever panicked holding it: a take or a give is whole or not begun.
#[cfg(test)]
fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// SAFETY: every block is one of an arena of `PayloadArena`'s own shape, which stands until the
// process ends or its test returns.
#[cfg(test)]
unsafe impl super::PayloadMemory for TestMemory {
    const SLOTS: bool = true;

    fn take(bytes: usize, kind: usize) -> Option<NonNull<u8>> {
        if let Some(answer) = taken(bytes, kind) {
            return answer;
        }
        let mut shared = shared();
        let own = shared
            .0
            .get_or_insert_with(|| laid(1 << 20).expect("an arena"));
        own.arena.take_holding(bytes, kind).map(|(at, _)| at)
    }

    unsafe fn give_back(at: NonNull<u8>, _: usize) {
        // SAFETY: the caller's: a block one of the two arenas handed out.
        if unsafe { given_back(at) } {
            return;
        }
        let mut shared = shared();
        let given = shared
            .0
            .as_mut()
            // SAFETY: as above, the block of the shared one, given back once.
            .and_then(|own| unsafe { own.arena.give(at) });
        assert!(given.is_some(), "a block goes back to the arena it lies in");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::PayloadMemory;

    /// Inside [`blocks_of_an_arena`] a block is the test's own arena's and goes back to it, a block
    /// taken before is no block of it and goes back to the memory it came from, and a take is the
    /// memory's own again after. Turned red by an arena that answers for a block it did not hand
    /// out, or by a thread left with an arena once its test returned.
    #[test]
    fn a_block_is_given_back_to_the_arena_it_lies_in() {
        let before = TestMemory::take(64, 0).expect("room");
        blocks_of_an_arena(1 << 16, |room| {
            let whole = room + HEAD;
            assert_eq!(arena_free_bytes(), whole);
            let own = taken(64, 0).flatten().expect("room");
            assert!(arena_free_bytes() < whole);
            // SAFETY: the first is a block of the shared arena, which this one is asked of and
            // gives back nothing; the second is this one's, given back once.
            unsafe {
                assert!(!given_back(before), "another arena's");
                assert!(given_back(own), "its own");
            }
            assert_eq!(arena_free_bytes(), whole);
            assert_eq!(blocks_refused(|| taken(64, 0)), Some(None));
        });
        assert!(taken(64, 0).is_none(), "the memory's own again");
        assert_eq!(arena_free_bytes(), 0, "and no arena left");
        // SAFETY: the block taken first, given back once.
        unsafe { TestMemory::give_back(before, 64) };
    }
}
