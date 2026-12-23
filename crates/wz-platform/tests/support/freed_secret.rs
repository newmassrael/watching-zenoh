// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of a test binary that looks for the secrets a thread names in each block the
//! thread gives back, just before it is given back, and in each block it took and has not given
//! back when it stops looking: no byte is read of a block already given back.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};

thread_local! {
    static SECRETS: Cell<&'static [&'static [u8]]> = const { Cell::new(&[]) };
    static LEFT: Cell<usize> = const { Cell::new(0) };
    /// The blocks taken while a run is looked at and not given back, a null for none.
    static TAKEN: RefCell<[(*mut u8, usize); MOST_TAKEN]> =
        const { RefCell::new([(std::ptr::null_mut(), 0); MOST_TAKEN]) };
}

/// The most blocks a run may hold at once.
const MOST_TAKEN: usize = 4096;

/// Put `next` in the place that holds the block `at`, or a free one for a null.
fn replace_taken(at: *mut u8, next: (*mut u8, usize)) -> bool {
    TAKEN
        .try_with(|taken| {
            let mut taken = taken.borrow_mut();
            let place = taken.iter_mut().find(|(held, _)| *held == at);
            place.map(|place| *place = next).is_some()
        })
        .unwrap_or(false)
}

fn holds_any(block: &[u8], secrets: &[&[u8]]) -> bool {
    let holds = |secret: &&[u8]| block.windows(secret.len()).any(|bytes| bytes == *secret);
    secrets.iter().any(holds)
}

pub struct FreedSecrets;

// SAFETY: every call is the system allocator's, with the arguments it was given. A block is handed
// out zeroed, so all of it may be read as bytes until it is given back. A growth is the trait's own,
// an `alloc`, a copy and a `dealloc`, so the block grown out of is looked at too.
unsafe impl GlobalAlloc for FreedSecrets {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's.
        let at = unsafe { System.alloc_zeroed(layout) };
        let looked_at = SECRETS.try_with(|named| !named.get().is_empty());
        if looked_at == Ok(true) && !at.is_null() {
            assert!(
                replace_taken(std::ptr::null_mut(), (at, layout.size())),
                "a run of more blocks than the allocator follows"
            );
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if let Ok(secrets) = SECRETS.try_with(Cell::get) {
            // SAFETY: a live block of the layout's size, the caller's until the call below.
            let block = unsafe { std::slice::from_raw_parts(at, layout.size()) };
            if holds_any(block, secrets) {
                let _ = LEFT.try_with(|left| left.set(left.get() + 1));
            }
            if !secrets.is_empty() {
                replace_taken(at, (std::ptr::null_mut(), 0));
            }
        }
        // SAFETY: the caller's.
        unsafe { System.dealloc(at, layout) }
    }
}

/// How many blocks this thread took or gave back while `run` ran were left holding one of
/// `secrets`: given back as they were, or still held once `run` had returned.
pub fn left_by(secrets: &'static [&'static [u8]], run: impl FnOnce()) -> usize {
    LEFT.with(|left| left.set(0));
    SECRETS.with(|named| named.set(secrets));
    run();
    SECRETS.with(|named| named.set(&[]));
    let kept = TAKEN.with(|taken| {
        let taken = taken.replace([(std::ptr::null_mut(), 0); MOST_TAKEN]);
        taken
            .iter()
            .filter(|(at, len)| {
                // SAFETY: a block this thread took and has not given back, whole and written since
                // it was taken zeroed.
                !at.is_null()
                    && holds_any(unsafe { std::slice::from_raw_parts(*at, *len) }, secrets)
            })
            .count()
    });
    LEFT.with(Cell::get) + kept
}
