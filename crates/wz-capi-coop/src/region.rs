// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The state of a session whose shape the build fixes, as one struct: the session's registry (the
//! application's tables and its one face's), the rows each lays out beside it and the state of the
//! key space their keys lie in, whose blocks are a row of the session's arena past every row the
//! open writes (`registry::placed::AfterArena`). Its
//! size is its `size_of` and its layout its fields' offsets; the open takes it zeroed, the state of
//! the session's image (`crate::image::take_with_arena`), every table of it empty
//! (`ZeroEmpty`), and `StateRegion::place` opens its key space, lends the application's half its
//! rows, the bytes after the image's arena its half's own description sizes, by the
//! writes that description folds to, and hands its tables the key space
//! (`RegistryRegion::open`); a face's set lends its tables their rows where the region keeps them
//! as it is built (the face sets' build), so nothing is planned for the state at the open.
//!
//! A region is reached through a pointer to it, never by a reference to the whole: the tables'
//! rows and the key space's state lie in it beside the tables, reached through the tables, and a unique
//! reference to the whole would cover them too. Each field is projected from the pointer alone.
//!

#[cfg(wz_rows_apart)]
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};
use core::ptr::{addr_of_mut, NonNull};
use wz_capi_port::EngineCallbacks;

use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::key_arena::{KeyHead, KeySpace};
use wz_session_core::limits::SessionLimits;

use crate::engine::RegistryRegion;
use crate::engine::StatePlaces;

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
/// engine's record gives it. Each field's value is dropped by its handle, and none by the region.
/// Laid out as declared (`repr(C)`), the registry last: its tables keep places for as many rows as
/// the limits hold, which an open leaves unwritten, and ahead of the places an open writes they would
/// put those on a page of their own.
#[repr(C)]
pub struct StateRegion<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> {
    ahead: Ahead<Rec, Abi>,
    /// What nothing writes, so that the registry starts a page ([`TO_THE_PAGE`]).
    #[cfg(wz_rows_apart)]
    to_the_page: [MaybeUninit<u8>; TO_THE_PAGE],
    registry: RegistryRegion<Rec, Abi>,
}

/// The bytes from the end of what lies ahead of the registry to the next page of the session's
/// block: none where that end is on the block's first page, which the open writes anyway. Past it the
/// end is the sets of the rows told, as many as the build's limits make them, which the open leaves
/// unwritten: from the registry on it writes one run of fields, the
/// engine's and the arena's rows after it, which takes a page more where it starts inside one.
/// Counted for the port's callbacks, the ones a session is built of.
///
/// None where the open commits the block in parts (`build.rs`, `wz_rows_late`): it commits every page
/// up to the first run that waits, those bytes' own among them, so the page they would save the run is
/// one they take.
#[cfg(wz_rows_apart)]
const TO_THE_PAGE: usize = {
    type Ported = Ahead<crate::engine::LinklessParts, wz_capi_port::PortCallbacks>;
    let page = wz_host_sync::pages::ALIGN;
    let end = crate::image::state_from::<Ported>() + core::mem::size_of::<Ported>();
    if cfg!(wz_rows_late) || end <= page {
        0
    } else {
        end.next_multiple_of(page) - end
    }
};

/// What lies ahead of the registry, laid out as declared (`repr(C)`), the key space's state first:
/// every key the session makes is taken there, within a short displacement of the region whatever the
/// registry past it holds. The sets of the rows told next, where they lie apart from the tables: a row
/// told first writes their first words on the page the open wrote the key space's state on, and those
/// no row reaches part none of the fields the open writes from the registry on.
#[repr(C)]
struct Ahead<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> {
    keys: KeyHead,
    /// The sets of the rows told and gone, which the registry's tables reach by a handle.
    #[cfg(all(wz_rows_apart, not(wz_told_at_once)))]
    row_sets: wz_session_core::session_tables::told::RowSets,
    /// The values the state owns and its tasks reach by handles: its planes and its declaration
    /// watches, written by the open (`StatePlaces`), none of them laid out over rows here.
    places: StatePlaces<Rec, Abi>,
}

// SAFETY: the registry's region, the places, the rows' sets and the key space's state are
// `ZeroEmpty`; what lies between is a `MaybeUninit`.
unsafe impl<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> ZeroEmpty
    for StateRegion<Rec, Abi>
{
}

impl<Rec: wz_session_core::peer_row::PeerParts, Abi: EngineCallbacks> StateRegion<Rec, Abi> {
    /// Open the key space of the zeroed region at `region`, its state in the region and its blocks
    /// at `blocks`, its keys at most `limits` long and together at most the `KEY_ARENA_BYTES`
    /// `limits` states, hand it to the registry's application's tables and hand it back. Every table is empty at its zero bytes; the application's half is lent its rows here,
    /// `rows`, the bytes the session's image lays out after its arena for them
    /// (`crate::image::take_with_arena`), as `RegistryRegion::open` asks them, and held to the
    /// session's limits as it is bound (`RegistryRegion::bind`).
    ///
    /// # Safety
    /// `region` points at a `StateRegion` of all zero bytes, aligned, that nothing else reaches,
    /// and which neither moves nor is given back while a table or a key of it lives; `rows` are
    /// what `RegistryRegion::open` asks of them, standing as long; `blocks` is aligned to an
    /// arena's spans and its `limits.key_arena_bytes()` bytes are the space's alone, apart from
    /// the region, standing as long.
    pub(crate) unsafe fn place(
        region: NonNull<Self>,
        limits: &SessionLimits,
        rows: NonNull<u8>,
        blocks: NonNull<u8>,
    ) -> KeySpace {
        let at = region.as_ptr();
        // SAFETY: the key space's state field, projected from the region's pointer, aligned and
        // of zero bytes, before any key exists; no reference to it is made, so the space keeps the
        // block's provenance, and it stays in the region for as long as the tables do; the blocks
        // are the caller's, as above.
        let keys = unsafe {
            KeyHead::space_at(
                NonNull::new_unchecked(addr_of_mut!((*at).ahead.keys)),
                blocks,
                limits.key_arena_bytes(),
                limits.max_keyexpr_bytes_held(),
            )
        };
        // SAFETY: the registry of the caller's region, zeroed, which nothing else reaches and which
        // neither moves nor is given back while its half stands; the key space stays where it lies
        // for as long as the tables do; the rows are the caller's, as `open` asks them. The rows' sets
        // are the caller's region's too, a field of their own that the tables alone reach.
        unsafe {
            RegistryRegion::open(
                Self::registry_at(region),
                keys,
                #[cfg(all(wz_rows_apart, not(wz_told_at_once)))]
                NonNull::new_unchecked(addr_of_mut!((*at).ahead.row_sets)),
                rows,
            )
        };
        keys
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

    /// How far into a region its registry lies.
    #[cfg(all(test, feature = "std", wz_rows_apart))]
    pub(crate) const REGISTRY_AT: usize = core::mem::offset_of!(Self, registry);

    /// How far into a region the places of the state's own values lie.
    #[cfg(all(test, feature = "std", wz_rows_apart))]
    pub(crate) const PLACES_AT: usize =
        core::mem::offset_of!(Self, ahead) + core::mem::offset_of!(Ahead<Rec, Abi>, places);

    /// Where the places of the state's own values in the region at `region` lie.
    ///
    /// # Safety
    /// `region` points at a `StateRegion`.
    #[cfg(any(
        not(wz_face_spans),
        feature = "queryable",
        feature = "connectivity",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(crate) unsafe fn places_at(region: NonNull<Self>) -> NonNull<StatePlaces<Rec, Abi>> {
        // SAFETY: the caller's contract: a field of a region that lies at a pointer that is not
        // null is not null either.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*region.as_ptr()).ahead.places)) }
    }
}
