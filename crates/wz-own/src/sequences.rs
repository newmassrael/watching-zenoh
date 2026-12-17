// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Every short sequence of operations on a count and on a claim, run against a model of their
//! holders and compared after every step (the small-scope hypothesis: a defect of the protocol
//! shows in some short sequence over a small universe).
//!
//! The count's universe is one value whose place stands, at most three holders, and every
//! operation a holder or a pointer to the value can do: clone a holder, drop one, reach the value
//! by its place (kept or let go of at once), hand a holder's count out with its pointer and take it
//! back, and take another count of a place a holder keeps. The model is the number of live
//! holders; the count must equal it, the value must end exactly when it reaches 0, and a reach must
//! be refused exactly then. The claim's universe is one place and the takes and drops of it.

use core::cell::Cell;
use core::ptr::NonNull;
use std::vec::Vec;

use crate::{Claim, ClaimCell, CountLayout, DynCount, Owed};

/// The most holders of the count's universe.
const MOST: usize = 3;
/// The length of every sequence the count's enumeration runs.
const DEPTH: usize = 6;

/// A value with its count first, which records how often its last holder let go.
#[repr(C)]
struct Place {
    count: DynCount,
    ends: Cell<usize>,
}

// SAFETY: a `Place` starts with its count (`repr(C)`), which stands as long as the place, and its
// last run only counts.
unsafe impl CountLayout for Place {
    type Target = Place;

    fn count(at: NonNull<Place>) -> NonNull<DynCount> {
        at.cast()
    }
}

/// What a place's last holder runs: the place records it.
unsafe fn ended(count: NonNull<DynCount>) {
    // SAFETY: the count is the first field of a `Place` that stands.
    let place = unsafe { count.cast::<Place>().as_ref() };
    place.ends.set(place.ends.get() + 1);
}

/// One operation on the count's universe; `usize` picks a live holder.
#[derive(Clone, Copy, Debug)]
enum Op {
    Clone(usize),
    Drop(usize),
    /// A reach by the place, the holder kept.
    Reach,
    /// A reach by the place, let go of at once.
    ReachLetGo,
    /// A holder's count handed out with its pointer and taken back.
    RawTrip(usize),
    /// Another count taken of the place a holder keeps.
    AnotherOf(usize),
}

/// The operations open to `live` holders: none takes a holder past `MOST`.
fn choices(live: usize) -> Vec<Op> {
    let mut ops = Vec::new();
    ops.push(Op::ReachLetGo);
    if live < MOST {
        ops.push(Op::Reach);
    }
    for pick in 0..live {
        ops.push(Op::Drop(pick));
        ops.push(Op::RawTrip(pick));
        if live < MOST {
            ops.push(Op::Clone(pick));
            ops.push(Op::AnotherOf(pick));
        }
    }
    ops
}

/// Run `ops` on a fresh value of one holder, checking the count against the model after each
/// step; the number of live holders at the end.
fn run(ops: &[Op]) -> usize {
    let place = Place {
        count: DynCount::new(ended),
        ends: Cell::new(0),
    };
    let at = NonNull::from(&place);
    // SAFETY: the place's count of one holder, made by `DynCount::new`, handed over once; one
    // thread.
    let first = unsafe { Owed::<Place>::from_raw(at) };
    let mut holders = std::vec![first];
    for (step, op) in ops.iter().enumerate() {
        let live = holders.len();
        match *op {
            Op::Clone(pick) => holders.push(holders[pick].clone()),
            Op::Drop(pick) => drop(holders.swap_remove(pick)),
            Op::Reach | Op::ReachLetGo => {
                // SAFETY: the place stands for the whole run.
                let reached = unsafe { Owed::<Place>::retain_live(at) };
                assert_eq!(reached.is_some(), live > 0, "{ops:?} step {step}");
                if matches!(op, Op::Reach) {
                    holders.extend(reached);
                } else if let Some(reached) = reached {
                    assert_eq!(place.count.holders(), live + 1, "{ops:?} step {step}");
                    drop(reached);
                }
            }
            Op::RawTrip(pick) => {
                let raw = holders.swap_remove(pick).into_raw();
                assert_eq!(place.count.holders(), live, "{ops:?} step {step}");
                // SAFETY: the count `into_raw` handed out, taken back once.
                holders.push(unsafe { Owed::from_raw(raw) });
            }
            Op::AnotherOf(pick) => {
                let of = holders[pick].at();
                // SAFETY: `holders[pick]` holds a count for the length of the call.
                holders.push(unsafe { Owed::another_of(of) });
            }
        }
        let live = holders.len();
        assert_eq!(place.count.holders(), live, "{ops:?} step {step}");
        assert_eq!(
            place.ends.get(),
            usize::from(live == 0),
            "{ops:?} step {step}"
        );
    }
    let live = holders.len();
    drop(holders);
    assert_eq!(place.ends.get(), 1, "{ops:?}: ended once");
    assert_eq!(place.count.holders(), 0, "{ops:?}");
    live
}

/// Extend `prefix` by every operation open to `live` holders, run each sequence, and go on to
/// `DEPTH`; how many sequences ran.
fn search(prefix: &mut Vec<Op>, live: usize) -> usize {
    if prefix.len() == DEPTH {
        return 0;
    }
    let mut runs = 0;
    for op in choices(live) {
        prefix.push(op);
        let after = run(prefix);
        runs += 1 + search(prefix, after);
        prefix.pop();
    }
    runs
}

/// Every sequence of up to `DEPTH` operations on a value of one holder keeps the count equal to
/// its live holders, ends the value once and exactly when no holder is left, and refuses a reach
/// exactly then. Turned red by any take or give back that moves the count apart from the holders
/// (a refused reach that makes a holder and lets go of it, a clone or `another_of` that takes
/// none, an `into_raw` that gives its count back), or a value ended at another step.
#[test]
fn every_short_sequence_keeps_the_count_equal_to_the_holders() {
    let runs = search(&mut Vec::new(), 1);
    assert!(runs > 10_000, "the enumeration ran {runs} sequences");
}

/// One operation on the claim's universe.
#[derive(Clone, Copy, Debug)]
enum ClaimOp {
    /// A take, kept when it is not refused.
    Take,
    /// The claim held let go of.
    LetGo,
}

/// Every sequence of up to eight takes and drops of a place gives a claim exactly when no claim is
/// held, and a refused take leaves the held claim the place's one holder. Turned red by a refused
/// take that frees the place (the next take is not refused while a claim is held).
#[test]
fn every_short_sequence_of_claims_holds_the_place_once() {
    let mut sequences = 0;
    for length in 0..=8u32 {
        for bits in 0..(1u32 << length) {
            let place = ClaimCell::new(0usize);
            let mut held: Option<Claim<'_, usize>> = None;
            let mut model = false;
            for step in 0..length {
                let op = if bits & (1 << step) == 0 {
                    ClaimOp::Take
                } else {
                    ClaimOp::LetGo
                };
                match op {
                    ClaimOp::Take => {
                        let taken = place.try_claim();
                        assert_eq!(taken.is_some(), !model, "{bits:b} step {step}");
                        if let Some(mut claim) = taken {
                            *claim += 1;
                            held = Some(claim);
                            model = true;
                        }
                    }
                    ClaimOp::LetGo => {
                        held = None;
                        model = false;
                    }
                }
            }
            assert_eq!(held.is_some(), model);
            drop(held);
            assert!(place.try_claim().is_some(), "{bits:b}: free at the end");
            sequences += 1;
        }
    }
    assert_eq!(sequences, (1 << 9) - 1);
}
