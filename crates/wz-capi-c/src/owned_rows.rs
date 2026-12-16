// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The registry of every owned type and of its null, check and drop doors, which the gravestone
//! test walks: one row a type, entered before `main` by the macro that declares the type's
//! [`Owned`](crate::abi::Owned) (`crate::abi::owned_type!` and the opaque macros), and one row a
//! drop, entered by the drop itself (`crate::abi::owned_row!`), so a new type is walked without a
//! line of the test naming it, and a type whose drop enters no row is named. The layout table
//! (`crate::abi::layout_names`) names the owned types zenoh-c's header carries, and each of them
//! must have a row. A test build's alone: the library has no registry.
//!
//! The rule every row is held to: zenoh-c's header moves a value by copying it and writing the
//! source's gravestone with the type's null door, so a move of a gravestone moves a gravestone; a
//! drop of that gravestone lets nothing go and leaves it as it was, and the drop of the moved value
//! lets it go once and leaves the gravestone, as zenoh-c's own guide to its concepts states it ("The
//! source structure is set to an empty "gravestone" state, like after a drop operation"); and the
//! check door says a gravestone holds nothing and a live value holds one.
//! The test makes the value up (no release could take it), so the one drop body
//! ([`retire`](crate::abi::retire)) counts the release it would run instead of running it, on the
//! thread that asks ([`releases`]).

use std::cell::Cell;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

/// One owned type, or the null and drop doors of one.
pub(crate) struct Row {
    /// The owned type, as its declaration names it.
    ty: &'static str,
    door: Door,
    /// The row entered before this one.
    next: AtomicPtr<Row>,
}

/// What a row names.
pub(crate) enum Door {
    /// The type, entered where its [`Owned`](crate::abi::Owned) is declared: a type the registry
    /// knows of whether or not a drop of it is entered.
    Type,
    /// A drop of the type, and the null door the header's move writes the gravestone with.
    Drop(Doors),
}

/// The doors of one drop row, each a call on a block of the type.
pub(crate) struct Doors {
    /// The type's size.
    pub(crate) size: usize,
    /// Writes the type's gravestone into the block.
    pub(crate) gravestone: fn(*mut u8),
    /// Whether the value in the block holds anything its drop lets go of.
    pub(crate) holds: fn(*const u8) -> bool,
    /// The null door (zenoh-c `z_internal_*_null`): its C name and its call.
    pub(crate) null: (&'static str, fn(*mut u8)),
    /// The check door (zenoh-c `z_internal_*_check`): its C name and its call.
    pub(crate) check: (&'static str, fn(*const u8) -> bool),
    /// The drop door (zenoh-c `z_*_drop`), handed the block as its moved slot.
    pub(crate) drop: (&'static str, fn(*mut u8)),
}

impl Row {
    /// The row of `door` of the type `ty`.
    pub(crate) const fn new(ty: &'static str, door: Door) -> Self {
        Self {
            ty,
            door,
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
    std::iter::from_fn(move || {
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
    use std::collections::{BTreeMap, BTreeSet};

    /// The type a row names, the last segment of the path its declaration wrote.
    fn type_name(ty: &str) -> String {
        let last = ty.rsplit("::").next().unwrap_or(ty);
        last.chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// The types the registry knows of, and the drop rows of each.
    fn registry() -> (BTreeSet<String>, BTreeMap<String, Vec<&'static Doors>>) {
        let mut types = BTreeSet::new();
        let mut drops: BTreeMap<String, Vec<&'static Doors>> = BTreeMap::new();
        for row in rows() {
            match &row.door {
                Door::Type => {
                    types.insert(type_name(row.ty));
                }
                Door::Drop(doors) => drops.entry(type_name(row.ty)).or_default().push(doors),
            }
        }
        (types, drops)
    }

    /// The byte a made-up live value holds at `at`: never zero, so every field of the block reads
    /// live whichever the type reads, and different along the first 128 bytes, so a door that
    /// writes part of a block is seen.
    fn live_byte(at: usize) -> u8 {
        0x80 | (at % 0x80) as u8
    }

    /// A block of `size` bytes, aligned as every owned block is.
    fn block(size: usize) -> Vec<u64> {
        vec![0u64; size.div_ceil(std::mem::size_of::<u64>())]
    }

    /// The first `size` bytes of `block`.
    fn bytes_of(block: &[u64], size: usize) -> Vec<u8> {
        // SAFETY: `block` holds at least `size` bytes, every one initialised.
        unsafe { std::slice::from_raw_parts(block.as_ptr().cast::<u8>(), size) }.to_vec()
    }

    /// Walk one type through the header's move and one of its drops: what each step found
    /// against the rule, `None` when it held.
    fn walk(ty: &str, doors: &Doors) -> Option<String> {
        let size = doors.size;
        let (nulled_by, null) = doors.null;
        let (checked_by, check) = doors.check;
        let (dropped_by, let_go) = doors.drop;
        if check(ptr::null()) {
            return Some(format!(
                "{ty}: {checked_by} says a null pointer holds a value"
            ));
        }
        null(ptr::null_mut());
        let mut grave = block(size);
        (doors.gravestone)(grave.as_mut_ptr().cast());
        let gravestone = bytes_of(&grave, size);
        if (doors.holds)(grave.as_ptr().cast()) {
            return Some(format!("{ty}: its gravestone holds something"));
        }
        if check(grave.as_ptr().cast()) {
            return Some(format!(
                "{ty}: {checked_by} says its gravestone holds a value"
            ));
        }
        let value: Vec<u8> = (0..size).map(live_byte).collect();
        let mut source = block(size);
        let mut target = block(size);
        let source_at = source.as_mut_ptr().cast::<u8>();
        let target_at = target.as_mut_ptr().cast::<u8>();
        // SAFETY: `source` holds `size` bytes.
        unsafe { ptr::copy_nonoverlapping(value.as_ptr(), source_at, size) };
        if !check(source_at) {
            return Some(format!(
                "{ty}: {checked_by} says a live value holds nothing"
            ));
        }
        // zenoh-c's header move: `*this_ = x->_this; z_internal_*_null(&x->_this);`.
        let header_move = |to: *mut u8, from: *mut u8| {
            // SAFETY: two blocks of `size` bytes each.
            unsafe { ptr::copy_nonoverlapping(from, to, size) };
            null(from);
        };
        header_move(target_at, source_at);
        if bytes_of(&source, size) != gravestone {
            return Some(format!("{ty}: {nulled_by} did not leave the gravestone"));
        }
        if check(source_at) || !check(target_at) {
            return Some(format!(
                "{ty}: {checked_by} does not say the move left the value in its target alone"
            ));
        }
        let mut again: Vec<u64> = block(size);
        let again_at = again.as_mut_ptr().cast::<u8>();
        header_move(again_at, source_at);
        if bytes_of(&again, size) != gravestone || bytes_of(&source, size) != gravestone {
            return Some(format!(
                "{ty}: a move of the gravestone moved more than one"
            ));
        }
        if check(again_at) {
            return Some(format!(
                "{ty}: {checked_by} says the gravestone a move carried holds a value"
            ));
        }
        let freed = releases(|| let_go(source_at));
        if freed != 0 {
            return Some(format!(
                "{ty}: {dropped_by} of the gravestone let go {freed} times"
            ));
        }
        if bytes_of(&source, size) != gravestone {
            return Some(format!(
                "{ty}: {dropped_by} of the gravestone wrote into it"
            ));
        }
        let held = usize::from((doors.holds)(target_at));
        let freed = releases(|| let_go(target_at));
        if freed != held {
            return Some(format!(
                "{ty}: {dropped_by} of the moved value let go {freed} times, not {held}"
            ));
        }
        if bytes_of(&target, size) != gravestone {
            return Some(format!("{ty}: {dropped_by} did not leave the gravestone"));
        }
        if check(target_at) {
            return Some(format!(
                "{ty}: {checked_by} says what {dropped_by} left holds a value"
            ));
        }
        let freed = releases(|| let_go(target_at));
        if freed != 0 {
            return Some(format!("{ty}: a second {dropped_by} let go {freed} times"));
        }
        None
    }

    /// Every owned type follows the one rule after the header's move: its null door writes the
    /// gravestone, a move of that gravestone moves a gravestone, a drop of it lets nothing go, the
    /// drop of the moved value lets it go once and leaves the gravestone, and the check door says
    /// a gravestone holds nothing and a live value holds one. A type the layout table names with no row, and
    /// a type the registry knows of with no drop in it, fail too: its drop is not the rule's
    /// body. Turned red by a drop of its own (a body that does not call `crate::abi::retire`
    /// enters no row), a release that runs for a gravestone (`if !taken.holds()` in
    /// `crate::abi::retire` gone), a gravestone written after the release, a null door that writes
    /// another value than the drop leaves, or a check door that reads another field than the
    /// gravestone clears (`z_internal_keyexpr_check` reading anything but the handle).
    #[test]
    fn every_owned_type_leaves_a_gravestone_after_a_move() {
        let (types, drops) = registry();
        assert!(
            types.contains("z_owned_config_t") && drops.contains_key("z_owned_config_t"),
            "the registry is entered before main: it holds the config and its drop"
        );
        let mut found = Vec::new();
        for name in crate::abi::layout_names() {
            if name.contains("_owned_") && !name.contains('/') && !types.contains(name) {
                found.push(format!("{name}: the layout table names it and no row does"));
            }
        }
        for ty in &types {
            if !drops.contains_key(ty) {
                found.push(format!("{ty}: no drop of it is on the rule's body"));
            }
        }
        for (ty, doors) in &drops {
            if !types.contains(ty) {
                found.push(format!("{ty}: a drop row of a type with no type row"));
            }
            found.extend(doors.iter().filter_map(|doors| walk(ty, doors)));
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

    /// A drop a test closure is made with: never run, as no closure made here is dropped.
    unsafe extern "C" fn no_drop(_context: *mut std::ffi::c_void) {}

    /// What the check door says of a closure its constructor made with a drop and a context and
    /// no call.
    fn checked_with_no_call<T, C: Default>(
        ctor: unsafe extern "C" fn(
            *mut T,
            C,
            crate::abi::z_closure_drop_callback_t,
            *mut std::ffi::c_void,
        ),
        check: unsafe extern "C" fn(*const T) -> bool,
    ) -> bool {
        let mut closure = std::mem::MaybeUninit::<T>::uninit();
        let mut context = 0u8;
        // SAFETY: a writable block of the closure, which the constructor fills whole; it is never
        // dropped, so its drop never runs.
        unsafe {
            ctor(
                closure.as_mut_ptr(),
                C::default(),
                Some(no_drop),
                (&raw mut context).cast(),
            );
            check(closure.as_ptr())
        }
    }

    /// A closure made with a drop and a context and no call holds something: zenoh-c's check
    /// reads a closure as empty only when its call, its drop and its context are all unset, so a
    /// program that made one with no call drops it to run its drop. Turned red by a check that
    /// reads the call alone (the closure arm of `crate::abi::owned_type!`
    /// reading `v.call.is_some()` only).
    #[test]
    fn a_closure_made_with_no_call_is_checked_as_set() {
        let mut found = Vec::new();
        let mut checked = |door: &'static str, set: bool| {
            if !set {
                found.push(door);
            }
        };
        checked(
            "z_internal_closure_sample_check",
            checked_with_no_call(
                crate::sub::z_closure_sample,
                crate::handlers::z_internal_closure_sample_check,
            ),
        );
        checked(
            "zc_internal_closure_log_check",
            checked_with_no_call(
                crate::log::zc_closure_log,
                crate::log::zc_internal_closure_log_check,
            ),
        );
        checked(
            "z_internal_closure_zid_check",
            checked_with_no_call(
                crate::zid::z_closure_zid,
                crate::zid::z_internal_closure_zid_check,
            ),
        );
        checked(
            "z_internal_closure_matching_status_check",
            checked_with_no_call(
                crate::matching::z_closure_matching_status,
                crate::matching::z_internal_closure_matching_status_check,
            ),
        );
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        checked(
            "z_internal_closure_link_check",
            checked_with_no_call(
                crate::events::z_closure_link,
                crate::events::z_internal_closure_link_check,
            ),
        );
        #[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
        checked(
            "ze_internal_closure_miss_check",
            checked_with_no_call(
                crate::advanced::ze_closure_miss,
                crate::advanced::ze_internal_closure_miss_check,
            ),
        );
        assert!(
            found.is_empty(),
            "these checks read a closure with no call as empty: {found:?}"
        );
    }
}
