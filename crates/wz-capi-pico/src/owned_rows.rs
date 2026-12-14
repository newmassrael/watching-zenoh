// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The registry of the doors of every owned type, which the gravestone test walks: one row a door,
//! entered before `main` by the door itself (`crate::abi::owned_row!`, in the body of each take and
//! drop the families emit), and one row a type beside its facts (`crate::abi::impl_type_facts!`),
//! so a type a family makes is walked without a line of the test naming it, and a type whose drop
//! enters no row is named. A test build's alone: the library has no registry.
//!
//! The rule every row is held to: a move leaves its source a gravestone, every byte zero, and a
//! drop of a gravestone lets nothing go; the value the move carried is let go of once by its drop.
//! The test makes the value up (no release could take it), so the one drop body counts the release
//! it would run instead of running it, on the thread that asks ([`releases`]).

use core::cell::Cell;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

use crate::abi::TypeFacts;

/// One door of one owned type, or the type itself.
pub(crate) struct Row {
    /// The owned type, as its family names it.
    ty: &'static str,
    /// The facts the rule's bodies read of the type.
    facts: fn() -> &'static TypeFacts,
    door: Door,
    /// What writes a live value of the type into a zeroed block, for a type whose doors read the
    /// value before the rule's body does (an encoding's drop reads its id); `None` for a type any
    /// bytes make a live value of.
    live: Option<unsafe fn(*mut u8)>,
    /// The row entered before this one.
    next: AtomicPtr<Row>,
}

/// What a row names, a door by its C name first.
#[derive(Clone, Copy)]
pub(crate) enum Door {
    /// The type's facts, entered by the family that made them: a type the registry knows of
    /// whether or not a door of it is entered.
    Facts,
    /// Moves the value of the second block into the first (pico `z_*_take`).
    Take(&'static str, fn(*mut u8, *mut u8)),
    /// Lets the value of the block go (pico `z_*_drop`, `z_undeclare_*`).
    Drop(&'static str, fn(*mut u8)),
}

impl Row {
    /// The row of `door` of the type `ty`.
    pub(crate) const fn new(
        ty: &'static str,
        facts: fn() -> &'static TypeFacts,
        door: Door,
        live: Option<unsafe fn(*mut u8)>,
    ) -> Self {
        Self {
            ty,
            facts,
            door,
            live,
            next: AtomicPtr::new(ptr::null_mut()),
        }
    }
}

/// The row entered last.
static HEAD: AtomicPtr<Row> = AtomicPtr::new(ptr::null_mut());

/// Enter `row`: run once for each row, by the loader, before `main`.
pub(crate) fn enter(row: &'static Row) {
    let at = ptr::from_ref(row).cast_mut();
    let mut head = HEAD.load(Ordering::Acquire);
    loop {
        row.next.store(head, Ordering::Relaxed);
        match HEAD.compare_exchange_weak(head, at, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(seen) => head = seen,
        }
    }
}

/// Every row entered.
fn rows() -> impl Iterator<Item = &'static Row> {
    let mut at = HEAD.load(Ordering::Acquire);
    core::iter::from_fn(move || {
        // SAFETY: every pointer in the list is a `static` row `enter` was handed.
        let row = unsafe { at.as_ref() }?;
        at = row.next.load(Ordering::Acquire);
        Some(row)
    })
}

std::thread_local! {
    /// The releases the one drop body counted instead of running, on a thread inside [`releases`].
    static COUNTED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Whether the release the one drop body is about to run is counted instead of run: `true` on a
/// thread inside [`releases`], whose blocks hold values the test made up.
pub(crate) fn counted_instead() -> bool {
    COUNTED.with(|counted| match counted.get() {
        Some(seen) => {
            counted.set(Some(seen + 1));
            true
        }
        None => false,
    })
}

/// The releases `run` asks of the one drop body, counted and not run.
fn releases(run: impl FnOnce()) -> usize {
    COUNTED.with(|counted| counted.set(Some(0)));
    run();
    COUNTED.with(Cell::take).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    /// A take door: its C name and its call.
    type TakeDoor = (&'static str, fn(*mut u8, *mut u8));

    /// A drop door: its C name and its call.
    type DropDoor = (&'static str, fn(*mut u8));

    /// The doors of one owned type the registry holds.
    struct Doors {
        facts: fn() -> &'static TypeFacts,
        live: Option<unsafe fn(*mut u8)>,
        takes: Vec<TakeDoor>,
        drops: Vec<DropDoor>,
    }

    /// The type a row names, the last segment of the path its family wrote.
    fn type_name(ty: &str) -> String {
        let last = ty.rsplit("::").next().unwrap_or(ty);
        last.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// The rows by the type they name.
    fn doors() -> BTreeMap<String, Doors> {
        let mut doors = BTreeMap::new();
        for row in rows() {
            let entry = doors.entry(type_name(row.ty)).or_insert_with(|| Doors {
                facts: row.facts,
                live: None,
                takes: Vec::new(),
                drops: Vec::new(),
            });
            entry.live = entry.live.or(row.live);
            match row.door {
                Door::Facts => {}
                Door::Take(name, run) => entry.takes.push((name, run)),
                Door::Drop(name, run) => entry.drops.push((name, run)),
            }
        }
        doors
    }

    /// The byte a made-up live value holds at `at`: never zero, so every word of the block is live
    /// whichever the type reads, and different along the first 128 bytes, so a move that carries
    /// part of a block is seen.
    fn live_byte(at: usize) -> u8 {
        0x80 | (at % 0x80) as u8
    }

    /// A block of `size` bytes, aligned as every owned block is.
    fn block(size: usize) -> Vec<u64> {
        vec![0u64; size.div_ceil(core::mem::size_of::<u64>())]
    }

    /// The first `size` bytes of `block`.
    fn bytes_of(block: &[u64], size: usize) -> Vec<u8> {
        // SAFETY: `block` holds at least `size` bytes, every one initialised.
        unsafe { core::slice::from_raw_parts(block.as_ptr().cast::<u8>(), size) }.to_vec()
    }

    /// Walk one type through one of its takes (the rule's own move when it has none) and one of
    /// its drops: what each step found against the rule, empty when it held.
    fn walk(
        ty: &str,
        facts: &TypeFacts,
        live: Option<unsafe fn(*mut u8)>,
        take: Option<TakeDoor>,
        (dropped_by, let_go): DropDoor,
    ) -> Option<String> {
        let size = facts.size();
        let value = match live {
            Some(write) => {
                let mut made = block(size);
                // SAFETY: a zeroed block of the type's size, which the type's own writer fills.
                unsafe { write(made.as_mut_ptr().cast()) };
                bytes_of(&made, size)
            }
            None => (0..size).map(live_byte).collect(),
        };
        let mut source = block(size);
        let mut target = block(size);
        let source_at = source.as_mut_ptr().cast::<u8>();
        let target_at = target.as_mut_ptr().cast::<u8>();
        // SAFETY: `source` holds `size` bytes.
        unsafe { ptr::copy_nonoverlapping(value.as_ptr(), source_at, size) };
        let moved_by = match take {
            Some((name, run)) => {
                run(target_at, source_at);
                name
            }
            None => {
                // SAFETY: two blocks of the type's size.
                unsafe { crate::abi::obj_move(target_at, source_at, facts) };
                "the rule's move"
            }
        };
        if bytes_of(&source, size).iter().any(|&byte| byte != 0) {
            return Some(format!("{ty}: {moved_by} left its source live"));
        }
        if bytes_of(&target, size) != value {
            return Some(format!("{ty}: {moved_by} did not carry the value"));
        }
        let freed = releases(|| let_go(source_at));
        if freed != 0 {
            return Some(format!(
                "{ty}: {dropped_by} of the gravestone let go {freed} times"
            ));
        }
        if bytes_of(&source, size).iter().any(|&byte| byte != 0) {
            return Some(format!(
                "{ty}: {dropped_by} of the gravestone wrote into it"
            ));
        }
        let freed = releases(|| let_go(target_at));
        if freed != 1 {
            return Some(format!(
                "{ty}: {dropped_by} of the moved value let go {freed} times"
            ));
        }
        None
    }

    /// Every owned type the registry holds follows the one rule after a move: through each of its
    /// takes and each of its drops, the move leaves the source every byte zero, a drop of that
    /// gravestone lets nothing go, and the drop of the moved value lets it go once. A type the
    /// registry knows of with no drop in it fails too: its drop is not the rule's body. Turned red
    /// by a take that copies and leaves the source (`core::ptr::write_bytes(src, 0, size)` in
    /// `crate::abi::take_block` gone, or a take of its own that copies), a drop that runs its
    /// release for a gravestone (`|| !facts.holds(obj)` in `crate::abi::obj_retire` gone), a drop
    /// of its own beside facts (`z_bytes_drop` off its family), or a family door whose body calls
    /// another type's facts.
    #[test]
    fn every_owned_type_leaves_a_gravestone_after_a_move() {
        let doors = doors();
        assert!(
            doors.contains_key("z_owned_config_t"),
            "the registry is entered before main: it holds the config's doors"
        );
        let mut found = Vec::new();
        for (ty, doors) in &doors {
            let facts = (doors.facts)();
            if doors.drops.is_empty() {
                found.push(format!("{ty}: no drop of it is on the rule's body"));
                continue;
            }
            let takes: Vec<Option<TakeDoor>> = if doors.takes.is_empty() {
                vec![None]
            } else {
                doors.takes.iter().copied().map(Some).collect()
            };
            for take in &takes {
                for let_go in &doors.drops {
                    found.extend(walk(ty, facts, doors.live, *take, *let_go));
                }
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    /// A release the one drop body runs outside [`releases`] is run, not counted: the count is
    /// the asking thread's alone, so the tests that run beside this one let their values go.
    #[test]
    fn a_release_outside_the_count_is_run() {
        assert!(!counted_instead());
        assert_eq!(releases(|| assert!(counted_instead())), 1);
        assert!(!counted_instead());
    }
}
