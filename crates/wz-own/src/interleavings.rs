// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The kernel's counts and claims on threads, every interleaving of them searched by loom under
//! the C11 memory model (a test build with `--cfg loom`, `RUSTFLAGS="--cfg loom"`, which makes
//! every atomic of the kernel loom's: `crate::sync`). Each scenario writes the held value through
//! a cell loom tracks, so an order too weak for the protocol shows as a race on that cell, and
//! states what every interleaving must end with.

use core::ptr::NonNull;
use std::boxed::Box;

use loom::cell::UnsafeCell as Tracked;
use loom::sync::atomic::{AtomicUsize, Ordering};
use loom::sync::Arc;
use loom::thread;

use crate::{ClaimCell, CountLayout, DynCount, Owed, RetiresFirst};

/// A value of the heap with its count first, two cells its holders write, and the account of its
/// ends the test reads after the value is gone.
#[repr(C)]
struct Boxed {
    count: DynCount,
    first: Tracked<usize>,
    second: Tracked<usize>,
    ends: Arc<AtomicUsize>,
}

// SAFETY: each cell is written by one holder and read by the last, after every holder's release,
// which is the ordering the scenarios have loom check; the rest is atomic.
unsafe impl Sync for Boxed {}

// SAFETY: a `Boxed` starts with its count (`repr(C)`), which stands until its last holder frees it.
unsafe impl CountLayout for Boxed {
    type Target = Boxed;

    fn count(at: NonNull<Boxed>) -> NonNull<DynCount> {
        at.cast()
    }
}

/// The last holder of a `Boxed` let go: it reads what each holder wrote, and the value is freed.
unsafe fn free_boxed(count: NonNull<DynCount>) {
    // SAFETY: the count is the first field of a `Boxed` of the heap, whose last holder this is,
    // so it is taken back once, here.
    let boxed = unsafe { Box::from_raw(count.cast::<Boxed>().as_ptr()) };
    let first = boxed.first.with(|value| {
        // SAFETY: every holder released before this, so no write of the cell is left.
        unsafe { *value }
    });
    let second = boxed.second.with(|value| {
        // SAFETY: as above.
        unsafe { *value }
    });
    assert_eq!(
        (first, second),
        (1, 1),
        "every holder's write is read by the last"
    );
    boxed.ends.fetch_add(1, Ordering::Relaxed);
}

/// The holder writes 1 in the one cell of the value `cell` names, which no other holder writes.
fn write(holder: &Owed<Boxed>, cell: impl FnOnce(&Boxed) -> &Tracked<usize>) {
    // SAFETY: the holder keeps the value, which is read through shared references alone.
    let boxed = unsafe { holder.at().as_ref() };
    cell(boxed).with_mut(|value| {
        // SAFETY: this holder is the cell's one writer, and the last holder reads it after every
        // release.
        unsafe { *value = 1 }
    });
}

/// Two holders on two threads each write their own cell and let go: whichever lets go last reads
/// both writes and frees the value, once. Turned red by a release whose order does not carry a
/// holder's write to the last (loom reports the race on the cell), or a last run twice or never.
#[test]
fn the_last_of_two_holders_reads_both_and_ends_the_value_once() {
    loom::model(|| {
        let ends = Arc::new(AtomicUsize::new(0));
        let at = NonNull::from(Box::leak(Box::new(Boxed {
            count: DynCount::new(free_boxed),
            first: Tracked::new(0),
            second: Tracked::new(0),
            ends: ends.clone(),
        })));
        // SAFETY: the value's count of one holder, made just above, handed over once.
        let one = unsafe { Owed::<Boxed>::from_raw(at) };
        let two = one.clone();
        let other = thread::spawn(move || {
            write(&two, |boxed| &boxed.second);
            drop(two);
        });
        write(&one, |boxed| &boxed.first);
        drop(one);
        other.join().expect("the other holder's thread");
        assert_eq!(ends.load(Ordering::Relaxed), 1, "ended once");
    });
}

/// A value whose place stands after its last holder, and the account of its ends.
#[repr(C)]
struct Standing {
    count: DynCount,
    ends: AtomicUsize,
}

// SAFETY: a `Standing` starts with its count (`repr(C)`), whose place stands as long as the test's
// `Arc` of it.
unsafe impl CountLayout for Standing {
    type Target = Standing;

    fn count(at: NonNull<Standing>) -> NonNull<DynCount> {
        at.cast()
    }
}

/// The last holder of a `Standing` let go: it records it, and the place stands.
unsafe fn note_end(count: NonNull<DynCount>) {
    // SAFETY: the count is the first field of a `Standing` the test keeps.
    let standing = unsafe { count.cast::<Standing>().as_ref() };
    standing.ends.fetch_add(1, Ordering::Relaxed);
}

/// A reach by the place races the last holder's release: it takes a count only while the value
/// has not ended, and never after, so the value ends exactly once whichever goes first. Turned red
/// by a reach that takes a count of a word at no holder (the value ends twice, or a holder of an
/// ended value is seen).
#[test]
fn a_reach_racing_the_last_release_never_holds_an_ended_value() {
    loom::model(|| {
        let standing = Arc::new(Standing {
            count: DynCount::new(note_end),
            ends: AtomicUsize::new(0),
        });
        let at = NonNull::from(&*standing);
        // SAFETY: the value's count of one holder, made just above, handed over once.
        let only = unsafe { Owed::<Standing>::from_raw(at) };
        let releasing = thread::spawn(move || drop(only));
        // SAFETY: the place stands while `standing` does, for the whole scenario.
        if let Some(reached) = unsafe { Owed::<Standing>::retain_live(at) } {
            assert_eq!(
                standing.ends.load(Ordering::Relaxed),
                0,
                "held, so not ended"
            );
            drop(reached);
        }
        releasing.join().expect("the releasing thread");
        assert_eq!(standing.ends.load(Ordering::Relaxed), 1, "ended once");
        assert_eq!(standing.count.holders(), 0);
    });
}

/// A parent whose place stands after its last holder, the cell of a child that reads it, which
/// its last holder's retiring walk writes, and the account of its ends.
#[repr(C)]
struct Parent {
    count: DynCount,
    child: Tracked<usize>,
    ends: AtomicUsize,
}

// SAFETY: the child's cell is read by a holder and written by the last, after every other
// holder's release, which is the ordering the scenario has loom check; the rest is atomic.
unsafe impl Sync for Parent {}

// SAFETY: a `Parent` starts with its count (`repr(C)`), whose place stands as long as the test's
// `Arc` of it.
unsafe impl CountLayout for Parent {
    type Target = Parent;

    fn count(at: NonNull<Parent>) -> NonNull<DynCount> {
        at.cast()
    }
}

impl RetiresFirst for Parent {
    fn retire_children(&self) {
        self.child.with_mut(|child| {
            // SAFETY: the last holder runs this, after every other holder's release.
            unsafe { *child = 0 }
        });
    }
}

/// The last holder of a `Parent` let go: its children retire, then it records its end.
unsafe fn retire_then_end(count: NonNull<DynCount>) {
    // SAFETY: the count is the first field of a `Parent` the test keeps.
    let parent = unsafe { count.cast::<Parent>().as_ref() };
    parent.retire_children();
    parent.ends.fetch_add(1, Ordering::Relaxed);
}

/// A reach by the place races the last holder's release of a parent that retires its child
/// first: a reach that takes a count reads the child before it is retired, and none takes one
/// once the walk began, so the walk writes after every read and runs once. Turned red by a reach
/// taken at no holder or a release whose order does not carry a holder's read to the walk (loom
/// reports the race on the child's cell), or by a walk run twice.
#[test]
fn a_reach_racing_a_parent_that_retires_its_child_never_reads_a_retired_child() {
    loom::model(|| {
        let parent = Arc::new(Parent {
            count: DynCount::new(retire_then_end),
            child: Tracked::new(1),
            ends: AtomicUsize::new(0),
        });
        let at = NonNull::from(&*parent);
        // SAFETY: the value's count of one holder, made just above, handed over once.
        let only = unsafe { Owed::<Parent>::from_raw(at) };
        let releasing = thread::spawn(move || drop(only));
        // SAFETY: the place stands while `parent` does, for the whole scenario.
        if let Some(reached) = unsafe { Owed::<Parent>::retain_live(at) } {
            let child = parent.child.with(|child| {
                // SAFETY: held, so the walk, the last holder's, has not begun.
                unsafe { *child }
            });
            assert_eq!(child, 1, "held, so not retired");
            drop(reached);
        }
        releasing.join().expect("the releasing thread");
        assert_eq!(
            parent.ends.load(Ordering::Relaxed),
            1,
            "retired and ended once"
        );
        let child = parent.child.with(|child| {
            // SAFETY: every holder let go, on threads joined above.
            unsafe { *child }
        });
        assert_eq!(child, 0, "the child was retired");
    });
}

/// Two threads take the same place: each that gets it writes its value, and the takes never hold
/// the place together. Turned red by a take or a release whose order does not carry the last
/// holder's write to the next (loom reports the race on the cell) or by two claims at once.
#[test]
fn two_takes_of_a_place_never_hold_it_together() {
    loom::model(|| {
        let place = Arc::new(ClaimCell::new(Tracked::new(0usize)));
        let claims = Arc::new(AtomicUsize::new(0));
        let take = |place: &ClaimCell<Tracked<usize>>, claims: &AtomicUsize| {
            if let Some(claim) = place.try_claim() {
                claim.with_mut(|value| {
                    // SAFETY: the claim is the place's one holder.
                    unsafe { *value += 1 }
                });
                claims.fetch_add(1, Ordering::Relaxed);
            }
        };
        let other = {
            let (place, claims) = (place.clone(), claims.clone());
            thread::spawn(move || take(&place, &claims))
        };
        take(&place, &claims);
        other.join().expect("the other taker's thread");
        let claim = place.try_claim().expect("free once both let go");
        let written = claim.with(|value| {
            // SAFETY: the claim is the place's one holder.
            unsafe { *value }
        });
        assert_eq!(
            written,
            claims.load(Ordering::Relaxed),
            "each claim wrote once"
        );
        assert!(written >= 1, "the first take is never refused");
    });
}
