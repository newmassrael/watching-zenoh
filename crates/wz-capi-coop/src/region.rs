// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The state of a session whose shape the build fixes, as one struct: the session's registry (the
//! application's tables and its one face's), the rows each lays out beside it and the key arena
//! their keys lie in. Its
//! size is its `size_of` and its layout its fields' offsets; the open takes it zeroed, the state of
//! the session's image (`crate::image::take_with_arena`), every table of it empty
//! (`ZeroEmpty`), and `StateRegion::place` opens its key arena, lends the application's half its
//! rows, a span of the session's arena its plan reserved from the half's own description, by the
//! writes that description folds to, and hands its tables the key arena
//! (`RegistryRegion::open`); a face's set lends its tables their rows where the region keeps them
//! as it is built (the face sets' build), so nothing is planned for the state at the open.
//!
//! A region is reached through a pointer to it, never by a reference to the whole: the tables'
//! rows and the key arena lie in it beside the tables, reached through the tables, and a unique
//! reference to the whole would cover them too. Each field is projected from the pointer alone.
//!
//! A session whose tables take their memory at their first row (`tables-on-use`) has no region:
//! its registry is its state's own value, and the places of its own values and its key budget lie
//! in a state of its own the allocator gives (`OwnState`, beside `StatePlaces`).

use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

use wz_session_core::bounded::{Arena, LendRefused, ZeroEmpty};
use wz_session_core::caps;
use wz_session_core::key_arena::{KeyArena, KeySpace};
use wz_session_core::limits::SessionLimits;

use crate::engine::StatePlaces;
use crate::engine::{app_row_bytes, RegistryRegion};

/// A value that lies in a field of a region and that this handle owns: reached through the
/// pointer to the field, never through a reference to the whole region, and dropped in place by
/// the handle's drop, which the region's own drop leaves to it (the field is a `MaybeUninit`). So
/// the order a value is let go in is its handle's, wherever the handle is held, while its memory
/// is the region's.
pub struct RegionField<T> {
    at: NonNull<T>,
}

impl<T> RegionField<T> {
    /// The handle of the value at `at`.
    ///
    /// # Safety
    /// `at` holds a value of `T` that nothing else drops or reaches but through this handle, and
    /// its memory stays, unmoved, until after the handle is dropped.
    pub unsafe fn new(at: NonNull<T>) -> Self {
        Self { at }
    }
}

impl<T> Deref for RegionField<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the value is the handle's alone (`Self::new`), so a shared borrow of the handle
        // is one of the value.
        unsafe { self.at.as_ref() }
    }
}

impl<T> DerefMut for RegionField<T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as `deref`; a unique borrow of the handle is the only one of the value.
        unsafe { self.at.as_mut() }
    }
}

impl<T> Drop for RegionField<T> {
    fn drop(&mut self) {
        // SAFETY: the value is the handle's alone and still in place (`Self::new`); it is dropped
        // once, here, and not reached after.
        unsafe { core::ptr::drop_in_place(self.at.as_ptr()) }
    }
}

// SAFETY: the handle owns its value as a `Box` does: it moves to another thread when the value may.
unsafe impl<T: Send> Send for RegionField<T> {}
// SAFETY: a shared handle hands out shared references to its value only.
unsafe impl<T: Sync> Sync for RegionField<T> {}

/// The state of a session of the build's shape: see the module documentation. The engine's record
/// of each face, `Rec`, lies in the place of the face's row, so the region's size is the one its
/// engine's record gives it. The key arena is the last field, so a region dropped in place lets
/// go of its keys after the registry, whose handle drops it first.
pub struct StateRegion<Rec: 'static, Abi: EngineCallbacks> {
    registry: RegistryRegion<Rec, Abi>,
    /// The values the state owns and its tasks reach by handles: its round and its planes,
    /// written by the open (`StatePlaces`), none of them laid out over rows here.
    places: StatePlaces<Rec, Abi>,
    keys: KeyArena<{ caps::KEY_ARENA_BYTES }>,
}

// SAFETY: the registry's region, the places and the key arena are `ZeroEmpty`.
unsafe impl<Rec: 'static, Abi: EngineCallbacks> ZeroEmpty for StateRegion<Rec, Abi> {}

impl<Rec: 'static, Abi: EngineCallbacks> StateRegion<Rec, Abi> {
    /// Open the key arena of the zeroed region at `region`, its keys at most `limits` long and
    /// together at most the bytes `limits` state (a lowered `KEY_ARENA_BYTES` holds the arena as an
    /// arena it lends from is held), hand it to the registry's application's tables and hand it
    /// back. Every table is empty at its zero bytes; the application's half is lent its rows here,
    /// the next span of `arena` (`RegistryRegion::open`), and held to the session's limits as it
    /// is bound (`RegistryRegion::bind`). Refused, taking nothing, where `arena` has not the
    /// span its plan reserves for them (`crate::arena::ArenaPlan::lay_app_rows`).
    ///
    /// # Safety
    /// `region` points at a `StateRegion` of all zero bytes, aligned, that nothing else reaches,
    /// and which neither moves nor is given back while a table or a key of it lives; `arena`'s
    /// memory stands, unmoved, as long.
    pub(crate) unsafe fn place(
        region: NonNull<Self>,
        limits: &SessionLimits,
        arena: &mut Arena,
    ) -> Result<KeySpace, LendRefused> {
        let rows = arena.lend_zeroed_span(Some(app_row_bytes::<Abi>()))?;
        let at = region.as_ptr();
        // SAFETY: the key arena field, projected from the region's pointer, aligned and of zero
        // bytes, before any key exists; no reference to it is made, so the space keeps the block's
        // provenance, and it stays in the region for as long as the tables do.
        let keys = unsafe {
            KeyArena::space_at(
                NonNull::new_unchecked(addr_of_mut!((*at).keys)),
                limits.key_arena_bytes(),
                limits.max_keyexpr_bytes_held(),
            )
        };
        // SAFETY: the registry of the caller's region, zeroed, which nothing else reaches and which
        // neither moves nor is given back while its half stands; the key arena stays in the region
        // for as long as the tables do; the rows are the arena's span lent above, zero, aligned,
        // of the arena's memory, which stands as long, and reached by the half alone.
        unsafe { RegistryRegion::open(Self::registry_at(region), keys, rows) };
        Ok(keys)
    }

    /// Where the registry of the region at `region` lies.
    ///
    /// # Safety
    /// `region` points at a `StateRegion`.
    pub(crate) unsafe fn registry_at(region: NonNull<Self>) -> NonNull<RegistryRegion<Rec, Abi>> {
        // SAFETY: the caller's contract: a field of a region that lies at a pointer that is not
        // null is not null either.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*region.as_ptr()).registry)) }
    }

    /// Where the places of the state's own values in the region at `region` lie.
    ///
    /// # Safety
    /// `region` points at a `StateRegion`.
    pub(crate) unsafe fn places_at(region: NonNull<Self>) -> NonNull<StatePlaces<Rec, Abi>> {
        // SAFETY: the caller's contract: a field of a region that lies at a pointer that is not
        // null is not null either.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*region.as_ptr()).places)) }
    }
}
