// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's table of faces: one place for each face the session may hold at once, each place
//! holding the face's value (its row of the session core and the column of what its watchers are
//! still to be told, [`FacePlace`]) and, beside it, the kind of face the place holds
//! ([`FaceKind`]), `None` for a free place.
//!
//! A face's value is many kilobytes and is written where it lies, never moved: a place is handed
//! to its maker uninitialised ([`FaceTable::take`]) and the value is dropped where it lies when
//! the face goes ([`FaceTable::let_go`]). Where the places lie is the store's
//! ([`PlaceStore`]): places a stride apart, in spans of the session's arena or in an array of a
//! region the build lays out, written by nothing until a face first takes the place, so a place no
//! face takes leaves its pages untouched ([`Strided::over`]); or an allocation of its own made at
//! the place's first use, where the session's tables take their memory on use (`Allocated`).
//! The kinds are a column apart from the places, so a walk of the held faces reads no free place's
//! bytes, and the column ends at the last place held, so a walk costs what the table holds and not
//! the faces the build has places for, a thousand of them in a build of zenoh's bounds.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::net::SocketAddr;
use core::ptr::{addr_of_mut, NonNull};

#[cfg(feature = "alloc")]
use crate::bounded::OnUse;
use crate::bounded::{BoundedVec, Lent, PlacedRows, Profile, SeqsGrow, Storage, TableLender};
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
use crate::face_plane::{Announced, FaceReports, Untold, UntoldChange};
use crate::session_zid::SessionZid;
use crate::table_growth::{FixedTable, GrownRows, TableGrowth};
use crate::transport_refusal::{EndpointAt, Refusal, TransportRefusal};
use crate::WhatAmI;

/// What a place of the face table holds: the dial role's face, a face whose link was taken from a
/// listener, a face attached to a link the program handed the session, or a group the session
/// joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceKind {
    /// The dial role's face, at the first place.
    Dial,
    /// A face whose link the session took from one of its listeners.
    Taken,
    /// A face whose link the program handed the session.
    Attached,
    /// A group the session joined, whose members are peers of its row.
    Group,
}

/// The value one place of the face table holds: the face's row of the session core `R`, what
/// the face's watchers are still to be told of it `T`, what the face's life left of its link
/// ([`FaceUp`]), and the record its engine keeps of the face's link `Rec` (none where the table
/// keeps no record).
pub struct FacePlace<R, T, Rec = ()> {
    /// The face's row.
    pub row: R,
    /// The face's arrival and departure its watchers are not told yet.
    pub told: T,
    /// What the face's life left of its link, written by the look at the life.
    pub up: FaceUp,
    /// The engine's record of the face's link and its dial: the place's own, so a reach of the
    /// place borrows the record and the row apart.
    pub record: Rec,
}

/// What a face's life left of its link, kept in the face's place under the session's lock: whether
/// it brought the link up since the engine last read that, why the last endpoint it tried came to
/// no link, and the names of the ends of the link its rows name. Nothing of the link's send place
/// or its dial.
#[derive(Debug, Default)]
pub struct FaceUp {
    /// Whether the life brought the link up since the engine last took this, which owes the
    /// link's peer the first turn of what the session tells it. Written by the look at the life
    /// (`SessionState::look`); taken by the engine.
    pub brought_up: bool,
    /// Why the last endpoint the life tried came to no link, the endpoint named by its row: what
    /// the session ends with when the life ends it, handed out once by the look that ends it.
    pub refusal: Option<TransportRefusal>,
    /// The names of the ends of the face's link its rows name, the face's table of texts: taken
    /// from what the link said as it came up, and kept with the place, so a departure untold is
    /// told with the names its row names.
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    pub names: crate::face::EndNames,
}

impl FaceUp {
    /// Keep why `endpoint` came to no link, `why`, in place of what was kept before: the last
    /// endpoint's refusal is the one the session ends with, save that a refusal no retry answers
    /// ([`Refusal::retries`]) stays over one a retry may: zenoh-pico's open answers with the last
    /// error that marked a locator failed over any other
    /// (`vendor/zenoh-pico/src/net/session.c:261-262` @ `return last_non_retryable_ret;`).
    pub fn keep(&mut self, endpoint: EndpointAt, why: Refusal) {
        // Every endpoint that came to no link is kept here, in each engine, so the library's log
        // is told of it here; a lost link was told of with its cause where it ended. Told by its
        // row and its cause's word: the refusal's text is the door's to write.
        if !matches!(why, Refusal::LinkLost) {
            let (list, row) = endpoint.row();
            crate::diag_warn!(
                target: crate::diag::LINK_TARGET,
                "{list} {row}: {}",
                why.cause()
            );
        }
        let holds_final = matches!(
            &self.refusal,
            Some(TransportRefusal::Unreachable(kept)) if !kept.why.retries()
        );
        if why.retries() && holds_final {
            return;
        }
        self.refusal = Some(TransportRefusal::unreachable(endpoint, why));
    }
}

/// Where the places of a face table lie, each valid for a value `Pl` and aligned for it.
///
/// # Safety
/// A place handed out for `at` is valid for reads and writes of a `Pl` and aligned for it, no
/// two places overlap, and a place stays where it is, unchanged by the store, for as long as the
/// store stands.
pub unsafe trait PlaceStore<Pl> {
    /// How many places the store has.
    fn places(&self) -> usize;

    /// Place `at`, made if the store makes its places at their first use: `None` past the places,
    /// or where the store has no room to make it.
    fn place(&mut self, at: usize) -> Option<NonNull<Pl>>;

    /// Place `at`, if it was made: `None` past the places, or before its first use.
    fn made(&self, at: usize) -> Option<NonNull<Pl>>;
}

/// Places one after another at a fixed stride: spans of the session's arena, or the array of a
/// region.
pub struct Strided<Pl> {
    base: NonNull<u8>,
    stride: usize,
    places: usize,
    _places: PhantomData<fn() -> Pl>,
}

// SAFETY: the store holds no value, only where the places lie; the table that holds the values
// is sent with it.
unsafe impl<Pl: Send> Send for Strided<Pl> {}
// SAFETY: as `Send`; a shared store hands out the places' addresses alone.
unsafe impl<Pl: Sync> Sync for Strided<Pl> {}

impl<Pl> Strided<Pl> {
    /// The `places` places that lie at `base`, `stride` bytes apart.
    ///
    /// # Safety
    /// `base` and each `stride` bytes after it, `places` times, are valid for reads and writes of a
    /// `Pl` and aligned for it, `stride` is at least a `Pl`'s size, and the memory stays where it is,
    /// reached by nothing else, for as long as the store stands.
    pub const unsafe fn over(base: NonNull<u8>, stride: usize, places: usize) -> Self {
        Self {
            base,
            stride,
            places,
            _places: PhantomData,
        }
    }

    /// Where place `at` starts, `None` past the places.
    fn at(&self, at: usize) -> Option<NonNull<Pl>> {
        if at >= self.places {
            return None;
        }
        let offset = at.checked_mul(self.stride)?;
        // SAFETY: `at` is short of the places, each `stride` bytes after the base inside the
        // memory the store was made over, which is not null.
        Some(unsafe { NonNull::new_unchecked(self.base.as_ptr().add(offset)).cast() })
    }
}

// SAFETY: each place lies `stride` bytes after the one before, at least a `Pl` apart, in memory
// the constructors' callers keep valid, aligned (the arena's spans and the region's array) and in
// place for as long as the store stands.
unsafe impl<Pl> PlaceStore<Pl> for Strided<Pl> {
    fn places(&self) -> usize {
        self.places
    }

    fn place(&mut self, at: usize) -> Option<NonNull<Pl>> {
        self.at(at)
    }

    fn made(&self, at: usize) -> Option<NonNull<Pl>> {
        self.at(at)
    }
}

/// Places each made at its first use in an allocation of its own and kept until the store is
/// dropped: where the session's tables take their memory on use. At most `N`, the build's bound;
/// the column of where each place lies is taken at the first place made, so a store of the bound
/// that made none is all zero bytes.
#[cfg(feature = "alloc")]
pub struct Allocated<Pl, const N: usize> {
    places: BoundedVec<Option<NonNull<Pl>>, N, OnUse>,
}

// SAFETY: the store holds no value, only the allocations the places lie in, which it gives back.
#[cfg(feature = "alloc")]
unsafe impl<Pl: Send, const N: usize> Send for Allocated<Pl, N> {}
// SAFETY: as `Send`.
#[cfg(feature = "alloc")]
unsafe impl<Pl: Sync, const N: usize> Sync for Allocated<Pl, N> {}

// SAFETY: zero bytes are a column of the build's bound that took no rows (`ZeroEmpty` of the
// on-use `BoundedVec`): no place made, so nothing to give back.
#[cfg(feature = "alloc")]
unsafe impl<Pl, const N: usize> crate::bounded::ZeroEmpty for Allocated<Pl, N> {}

#[cfg(feature = "alloc")]
impl<Pl, const N: usize> Allocated<Pl, N> {
    /// `places` places, held to the build's `N`, none made and no memory taken.
    pub const fn counted(places: usize) -> Self {
        const {
            assert!(
                core::mem::size_of::<Pl>() != 0,
                "a place of its own holds some bytes"
            )
        };
        Self {
            places: BoundedVec::counted(places),
        }
    }
}

#[cfg(feature = "alloc")]
impl<Pl, const N: usize> Drop for Allocated<Pl, N> {
    fn drop(&mut self) {
        for at in self.places.iter().flatten() {
            // SAFETY: the block was taken of `Pl`'s layout (`Self::place`) and is given back
            // once, here; the table that held a value in it dropped the value first.
            unsafe { crate::on_use::give_block(at.cast::<u8>(), core::alloc::Layout::new::<Pl>()) };
        }
    }
}

// SAFETY: each place is an allocation of `Pl`'s layout of its own, made once and kept, unmoved,
// until the store is dropped.
#[cfg(feature = "alloc")]
unsafe impl<Pl, const N: usize> PlaceStore<Pl> for Allocated<Pl, N> {
    fn places(&self) -> usize {
        self.places.count()
    }

    fn place(&mut self, at: usize) -> Option<NonNull<Pl>> {
        if at >= self.places.count() {
            return None;
        }
        // The column's first value takes every row; the rest of its count is filled behind it, so
        // a place's row is found by its index. A refused column leaves it empty and the place
        // unmade.
        if !self.places.holds_rows() {
            while self.places.push(None).is_ok() {}
        }
        let place = self.places.get_mut(at)?;
        if let Some(made) = *place {
            return Some(made);
        }
        // `Pl` has some bytes (`Self::counted`), so the policy's entry takes a block of it.
        let made = crate::on_use::take_block(core::alloc::Layout::new::<Pl>(), false)?.cast::<Pl>();
        *place = Some(made);
        Some(made)
    }

    fn made(&self, at: usize) -> Option<NonNull<Pl>> {
        self.places.get(at).copied().flatten()
    }
}

/// A place of a face table made and held by no face ([`FaceTable::make_place`]): what
/// [`FaceTable::fill`] fills. Not `Copy`, so it fills one face.
pub struct MadePlace<Pl> {
    at: usize,
    place: NonNull<Pl>,
}

/// The table of the session's faces: at most `N` places of the store `S`, each holding a face's
/// value `Pl` while its kind is set, `M`, what makes the value of a place as a face takes it
/// (the session's maker of each face's row), and `R`, the rows of the peers each face holds
/// beside its own ([`PeerRows`], or [`NoPeers`] for a session whose faces hold none). See the
/// module.
// `repr(C)`, the kinds last: every field the table's code reads lies at the same offset for every
// `N`, which only the kinds' storage is sized by (R4800: a capacity is data, not code).
#[repr(C)]
pub struct FaceTable<Pl, S: PlaceStore<Pl>, const N: usize, M = (), R: FacePeerRows = NoPeers> {
    store: S,
    maker: M,
    peers: R,
    /// The table owns the value of each held place.
    _values: PhantomData<Pl>,
    /// The kind of face each place holds, up to the last one held, `None` for a free one before
    /// it; a place past the rows is free. Walked through the count the rows keep, so the table's
    /// code is the same whatever `N` is.
    kinds: PlacedRows<Option<FaceKind>, N>,
}

impl<Pl, S: PlaceStore<Pl>, const N: usize> FaceTable<Pl, S, N> {
    /// A table of the places `store` has, none held, its values made by their takers alone.
    /// Places past `N` are never held.
    pub fn over(store: S) -> Self {
        Self::made_by(store, ())
    }
}

impl<Pl, S: PlaceStore<Pl>, const N: usize, M, R: FacePeerRows + Default>
    FaceTable<Pl, S, N, M, R>
{
    /// A table of the places `store` has, none held and holding no peer, whose values `maker`
    /// makes as each place is taken ([`Self::take`]). Places past `N` are never held.
    pub fn made_by(store: S, maker: M) -> Self {
        Self::made_with(store, maker, R::default())
    }
}

impl<Pl, S: PlaceStore<Pl>, const N: usize, M, R: FacePeerRows> FaceTable<Pl, S, N, M, R> {
    /// [`Self::made_by`], its faces' peers kept in `peers`, which holds none: rows the session's
    /// open lent or counted for them (`PeerRows::lent`, `PeerRows::counted`). Made as
    /// [`Self::write_in`] makes one and moved out: a table kept in a place of its own is written
    /// there instead.
    pub fn made_with(store: S, maker: M, peers: R) -> Self {
        let mut table = MaybeUninit::<Self>::uninit();
        // SAFETY: the place is a whole table's, aligned, and holds nothing; written whole, it is
        // read out once.
        unsafe {
            Self::write_in(NonNull::from(&mut table).cast(), store, maker, peers);
            table.assume_init()
        }
    }

    /// Write at `place` a table of the places `store` has, none held, whose values `maker` makes
    /// as each place is taken ([`Self::take`]), its faces' peers kept in `peers`, which holds
    /// none. The column of the places' kinds is made where it lies, with no row, so no frame holds
    /// it and the code that makes it is the same whatever `N` is. Places past `N` are never held.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it; what it held is overwritten
    /// without being dropped.
    pub unsafe fn write_in(place: NonNull<Self>, store: S, maker: M, peers: R) {
        let at = place.as_ptr();
        // SAFETY: the caller's contract: each field of the place is valid for writes and aligned,
        // not null as it lies inside the place, and is written once, whole.
        unsafe {
            PlacedRows::init_at(NonNull::new_unchecked(addr_of_mut!((*at).kinds)));
            addr_of_mut!((*at).store).write(store);
            addr_of_mut!((*at).maker).write(maker);
            addr_of_mut!((*at).peers).write(peers);
            addr_of_mut!((*at)._values).write(PhantomData);
        }
    }

    /// What makes the value of a place as a face takes it.
    pub fn maker(&self) -> &M {
        &self.maker
    }

    /// What makes the value of a place as a face takes it, to change.
    pub fn maker_mut(&mut self) -> &mut M {
        &mut self.maker
    }

    /// How many places the table has.
    pub fn places(&self) -> usize {
        self.store.places().min(self.kinds.room())
    }

    /// The kind of face place `at` holds, `None` for a free place or one past the places.
    pub fn kind(&self, at: usize) -> Option<FaceKind> {
        self.kinds.get(at).copied().flatten()
    }

    /// The first place past the dial role's that no face holds, where the next face taken beside
    /// it goes: `None` where every place is held, and in a table of the dial role's place alone.
    pub fn first_free_place(&self) -> Option<usize> {
        (1..self.places()).find(|&at| self.kind(at).is_none())
    }

    /// Make place `at` now, where the store makes its places at their first use: the place,
    /// which [`Self::fill`] fills with nothing to refuse, or `None` past the places or where the
    /// store has no room to make it. What lets a caller that cannot refuse when it takes a place
    /// refuse before then.
    pub fn make_place(&mut self, at: usize) -> Option<MadePlace<Pl>> {
        if at >= self.kinds.room() {
            return None;
        }
        let place = self.store.place(at)?;
        Some(MadePlace { at, place })
    }

    /// Take the free place `at` for a face of `kind`, its value written there by `make`, handed
    /// the table's maker, and lend the value: `None`, with `make` not run, for a place held or
    /// past the places, or one the store has no room to make.
    ///
    /// # Safety
    /// `make` writes the place it is handed whole.
    pub unsafe fn take(
        &mut self,
        at: usize,
        kind: FaceKind,
        make: impl FnOnce(&mut MaybeUninit<Pl>, &mut M),
    ) -> Option<&mut Pl> {
        if self.kind(at).is_some() {
            return None;
        }
        let made = self.make_place(at)?;
        // SAFETY: the place was made by this table now and holds no face; the caller's contract.
        Some(unsafe { self.fill(made, kind, make) })
    }

    /// Take the place `made` for a face of `kind`, its value written there by `make`, handed the
    /// table's maker, and lend the value: the place is made, so nothing here refuses or asks the
    /// store for memory.
    ///
    /// # Safety
    /// `made` was made by this table's [`Self::make_place`] and no face took its place since, and
    /// `make` writes the place it is handed whole.
    pub unsafe fn fill(
        &mut self,
        made: MadePlace<Pl>,
        kind: FaceKind,
        make: impl FnOnce(&mut MaybeUninit<Pl>, &mut M),
    ) -> &mut Pl {
        let MadePlace { at, place } = made;
        // SAFETY: the store's contract: the place is valid for writes of a `Pl`, aligned, and no
        // value lies there (no face took it), so it is handed out as uninitialised.
        make(
            unsafe { &mut *place.as_ptr().cast::<MaybeUninit<Pl>>() },
            &mut self.maker,
        );
        self.kinds.make_to(at.saturating_add(1), |_| None);
        if let Some(slot) = self.kinds.get_mut(at) {
            *slot = Some(kind);
        }
        // SAFETY: the caller's contract: `make` wrote the value whole; it is borrowed as the table.
        unsafe { &mut *place.as_ptr() }
    }

    /// The value of the face place `at` holds. Out of line, as each lookup below: every reach of a
    /// face by its place, in every caller, steps through one body of the store's lookup.
    #[inline(never)]
    pub fn get(&self, at: usize) -> Option<&Pl> {
        self.kind(at)?;
        // SAFETY: a held place holds a whole value (`Self::take`), borrowed as the table.
        self.store.made(at).map(|at| unsafe { &*at.as_ptr() })
    }

    /// The value of the face place `at` holds, to write.
    #[inline(never)]
    pub fn get_mut(&mut self, at: usize) -> Option<&mut Pl> {
        self.kind(at)?;
        // SAFETY: as `Self::get`, borrowed alone as the table is.
        self.store.made(at).map(|at| unsafe { &mut *at.as_ptr() })
    }

    /// The face of place `at` goes: its value is dropped where it lies and the place is free.
    /// Whether a face went: `false` for a free place, one past the places, and the dial role's,
    /// which stays for as long as the table does (only its drop lets that place go), as a session
    /// keeps its one transport while it lasts and redials into it.
    pub fn let_go(&mut self, at: usize) -> bool {
        if self.kind(at) == Some(FaceKind::Dial) {
            return false;
        }
        self.release(at)
    }

    /// The face of place `at` goes, whatever its kind: what `Self::let_go` does for every place
    /// but the dial role's, and what the table's end does for each. Out of line, the one body both
    /// step through.
    #[inline(never)]
    fn release(&mut self, at: usize) -> bool {
        let Some(slot) = self.kinds.get_mut(at) else {
            return false;
        };
        if slot.take().is_none() {
            return false;
        }
        // The column ends at the last place held.
        while self.kinds.last().is_some_and(Option::is_none) {
            self.kinds.pop();
        }
        // The face's peers go with it.
        self.peers.let_go_of(at);
        if let Some(place) = self.store.made(at) {
            // SAFETY: the place held a whole value, whose kind was set until now, and nothing
            // reaches it after this.
            unsafe { core::ptr::drop_in_place(place.as_ptr()) };
        }
        true
    }

    /// The value of the face place `at` holds, to write, with the values of every other place
    /// held, to read, in place order: what one face's dispatch writes while it counts the faces
    /// beside it.
    #[inline(never)]
    pub fn split_mut(&mut self, at: usize) -> Option<(&mut Pl, Beside<'_, Pl, S>)> {
        self.kind(at)?;
        let place = self.store.made(at)?;
        let beside = Beside {
            kinds: &self.kinds,
            store: &self.store,
            at,
            next: 0,
            _values: PhantomData,
        };
        // SAFETY: a held place holds a whole value (`Self::take`); no two places overlap (the
        // store's contract) and `Beside` hands out every held place but this one, so the value is
        // borrowed alone, for as long as the table is.
        Some((unsafe { &mut *place.as_ptr() }, beside))
    }

    /// The values of every held place, to read, in place order, each with its place: what a walk
    /// that reads each face reads ([`Held`]).
    pub fn held_places(&self) -> Held<'_, Pl, S> {
        Held {
            kinds: &self.kinds,
            store: &self.store,
            next: 0,
            _values: PhantomData,
        }
    }

    /// The values of every held place, to write, in place order, each with its place: what a walk
    /// that changes each face writes ([`HeldMut`]).
    pub fn held_places_mut(&mut self) -> HeldMut<'_, Pl, S> {
        HeldMut {
            kinds: &self.kinds,
            store: &self.store,
            next: 0,
            _values: PhantomData,
        }
    }

    /// The held places, in place order, each with its kind.
    pub fn taken(&self) -> impl Iterator<Item = (usize, FaceKind)> + '_ {
        self.kinds
            .iter()
            .take(self.places())
            .enumerate()
            .filter_map(|(at, kind)| kind.map(|kind| (at, kind)))
    }
}

/// The first held place at or after `*next` among `kinds`, which end at the last place held, the
/// store's places alone, and the place after it in `*next`: one body for every walk of a table's places, so a walk steps
/// through a call to it rather than a copy of the store's lookup in each caller.
#[inline(never)]
fn next_held<Pl, S: PlaceStore<Pl>>(
    kinds: &[Option<FaceKind>],
    store: &S,
    next: &mut usize,
    skip: Option<usize>,
) -> Option<(usize, NonNull<Pl>)> {
    let places = store.places().min(kinds.len());
    while *next < places {
        let at = *next;
        *next = at.saturating_add(1);
        if Some(at) == skip || kinds.get(at).is_none_or(Option::is_none) {
            continue;
        }
        if let Some(place) = store.made(at) {
            return Some((at, place));
        }
    }
    None
}

/// The values of the places a table holds, to read, in place order, each with its place
/// ([`FaceTable::held_places`]).
pub struct Held<'a, Pl, S> {
    kinds: &'a [Option<FaceKind>],
    store: &'a S,
    next: usize,
    _values: PhantomData<&'a Pl>,
}

impl<'a, Pl: 'a, S: PlaceStore<Pl>> Iterator for Held<'a, Pl, S> {
    type Item = (usize, &'a Pl);

    // Out of line, as the step it takes is: a walk of the faces is a loop in each of the session's
    // passes, and each that inlined the step's call and its checks carried a copy of them.
    #[inline(never)]
    fn next(&mut self) -> Option<(usize, &'a Pl)> {
        let (at, place) = next_held(self.kinds, self.store, &mut self.next, None)?;
        // SAFETY: a held place holds a whole value (`FaceTable::take`), borrowed as the table is,
        // for `'a`.
        Some((at, unsafe { &*place.as_ptr() }))
    }
}

/// The values of the places a table holds, to write, in place order, each with its place
/// ([`FaceTable::held_places_mut`]).
pub struct HeldMut<'a, Pl, S> {
    kinds: &'a [Option<FaceKind>],
    store: &'a S,
    next: usize,
    _values: PhantomData<&'a mut Pl>,
}

impl<'a, Pl: 'a, S: PlaceStore<Pl>> Iterator for HeldMut<'a, Pl, S> {
    type Item = (usize, &'a mut Pl);

    // Out of line, as `Held::next` is.
    #[inline(never)]
    fn next(&mut self) -> Option<(usize, &'a mut Pl)> {
        let (at, place) = next_held(self.kinds, self.store, &mut self.next, None)?;
        // SAFETY: a held place holds a whole value (`FaceTable::take`); no two places overlap (the
        // store's contract) and the walk hands each place out once, moving past it, so each value
        // is borrowed alone, for as long as the table is borrowed to write (`'a`).
        Some((at, unsafe { &mut *place.as_ptr() }))
    }
}

/// The values of the places a table holds beside one of them ([`FaceTable::split_mut`]), in place
/// order.
pub struct Beside<'a, Pl, S> {
    kinds: &'a [Option<FaceKind>],
    store: &'a S,
    at: usize,
    next: usize,
    _values: PhantomData<&'a Pl>,
}

impl<Pl, S> Clone for Beside<'_, Pl, S> {
    fn clone(&self) -> Self {
        Self {
            kinds: self.kinds,
            store: self.store,
            at: self.at,
            next: self.next,
            _values: PhantomData,
        }
    }
}

impl<'a, Pl: 'a, S: PlaceStore<Pl>> Iterator for Beside<'a, Pl, S> {
    type Item = &'a Pl;

    fn next(&mut self) -> Option<&'a Pl> {
        let (_, place) = next_held(self.kinds, self.store, &mut self.next, Some(self.at))?;
        // SAFETY: a held place holds a whole value; it is not the place the split hands out to
        // write, and the table is borrowed for `'a`.
        Some(unsafe { &*place.as_ptr() })
    }
}

impl<Pl, S: PlaceStore<Pl>, const N: usize, M, R: FacePeerRows> Drop for FaceTable<Pl, S, N, M, R> {
    fn drop(&mut self) {
        // To the last place held, not to `N`: one walk whatever the capacity. The dial role's
        // place goes here and nowhere else.
        for at in 0..self.kinds.len() {
            self.release(at);
        }
    }
}

/// What a peer of a face said of itself as it came: its zid, the address it speaks from and what it
/// is. A group's members are the peers of the group's face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerFacts {
    /// The peer's zid.
    pub zid: SessionZid,
    /// The address the peer speaks from.
    pub addr: SocketAddr,
    /// What the peer is.
    pub whatami: WhatAmI,
}

/// The key a peer's row is found by while it stands: the row and the order the peer came in among
/// every face's peers, so the key of a peer that went names nothing, even once another peer takes
/// its row, and a walk resumes from it past the peer it names ([`FaceTable::next_peer_after`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PeerId {
    row: u32,
    arrival: u64,
}

impl PeerId {
    /// Where the peer came in the order of every face's peers: later peers came after.
    pub fn arrival(&self) -> u64 {
        self.arrival
    }
}

/// What a face table keeps of its faces' peers: what lets go of a face's peers as the face goes.
pub trait FacePeerRows {
    /// The face at place `at` went: its peers go with it.
    fn let_go_of(&mut self, at: usize);
}

/// No peer of any face: a session whose faces hold none beside their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoPeers;

impl FacePeerRows for NoPeers {
    fn let_go_of(&mut self, _: usize) {}
}

/// The end of a chain of peer rows.
const NO_PEER: u32 = u32::MAX;

/// What the watchers of the faces are still to be told of a peer: its arrival and departure untold,
/// stamped in the one order of the faces' changes, and whether the peer went, its row kept for its
/// departure untold alone.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
struct PeerTold {
    untold: Untold<()>,
    gone: bool,
}

/// One peer's row: the place of the face it is a peer of, what it said of itself, the order it
/// came in, and the next row of the same face's peers.
struct PeerRow {
    face: usize,
    facts: PeerFacts,
    arrival: u64,
    next: u32,
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    told: PeerTold,
}

impl PeerRow {
    /// Whether the peer went, its row kept for its departure untold alone.
    fn gone(&self) -> bool {
        #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
        {
            self.told.gone
        }
        #[cfg(not(all(feature = "alloc", target_has_atomic = "ptr")))]
        {
            false
        }
    }
}

/// The place of a face that holds peers, and the first and the last row of its peers, in the
/// order they came.
#[derive(Clone, Copy)]
struct PeerChain {
    face: usize,
    first: u32,
    last: u32,
}

impl PeerChain {
    /// The chain face `face` takes with its first peer, holding none yet.
    const fn of(face: usize) -> Self {
        Self {
            face,
            first: NO_PEER,
            last: NO_PEER,
        }
    }
}

/// The rows of every face's peers, at most `PN`, each face's chained in the order its peers came
/// from one of `FN` chains, which the face holds from its first peer to its last: a peer past the
/// rows the table was given, or of a face that holds no chain while all `FN` are held, is refused.
///
/// The rows lie apart from the table, in the sequence of the storage policy `P`: a span the
/// session's open lends (`Self::lent`) or an allocation taken at the first peer
/// (`Self::counted`). So the table is a few words whatever `PN`, and the face table that holds
/// it is a value a frame holds while the open writes it; with the rows inline, a session that may
/// join many groups carried tens of kilobytes through each frame of its open. A row is written
/// only as a peer first takes it, so the rows past the most peers held at once are never written
/// and an arena's pages under them stay as the arena was handed. The chains are walked through
/// the count they keep ([`PlacedRows`]), so their code is the same whatever `FN` is.
///
/// A chain is found by its face's place rather than lying at it: `FN` counts the faces that may
/// hold peers at once (a session's groups), not the places of the face table, so a table of a
/// build that admits a thousand faces and joins one group holds one chain, not a thousand.
// `repr(C)`, the chains last: the rows' handle and the count lie at the same offsets for every
// `FN`, which only the chains' storage is sized by (R4800).
#[repr(C)]
pub struct PeerRows<
    const PN: usize,
    const FN: usize,
    P: Storage = Profile,
    G: TableGrowth = FixedTable,
> {
    rows: BoundedVec<Option<PeerRow>, PN, P>,
    arrivals: u64,
    /// The rows past those the policy gave, row `PN + i` the `i`-th, where the table grows (`G`)
    /// as a group's member table past its fixed rows: none, and no storage, where it does not.
    grown: G::Rows<Option<PeerRow>>,
    chains: PlacedRows<Option<PeerChain>, FN>,
}

impl<const PN: usize, const FN: usize, P: Storage, G: TableGrowth> Default
    for PeerRows<PN, FN, P, G>
{
    /// A table of the policy's own rows: none where the policy's rows are lent
    /// (`Self::lent` gives it some), the build's `PN` taken at the first peer where they are
    /// taken on use, and on the static and the growable policy rows of its own.
    fn default() -> Self {
        Self::over(BoundedVec::default())
    }
}

impl<const PN: usize, const FN: usize, P: Storage, G: TableGrowth> PeerRows<PN, FN, P, G> {
    /// The bytes of one row, as an arena lays the rows out: what a plan counts for each row it
    /// lends (`Self::lent`).
    pub const ROW_BYTES: usize = core::mem::size_of::<Option<PeerRow>>();

    /// The table over `rows`, no peer held: its `FN` chains made, none held by a face.
    fn over(rows: BoundedVec<Option<PeerRow>, PN, P>) -> Self {
        let mut chains = PlacedRows::new();
        chains.make_with(usize::MAX, |_| None);
        Self {
            rows,
            chains,
            grown: GrownRows::empty(),
            arrivals: 0,
        }
    }

    /// The row a new peer takes: the first one a peer that went freed, else the row past the last
    /// written, written now as free, else, where the table grows, a row grown past those the
    /// policy gave; `None` where every row the table was given is held and it does not grow.
    fn free_row(&mut self) -> Option<usize>
    where
        P: SeqsGrow,
    {
        if let Some(freed) = self
            .slots()
            .find_map(|(at, row)| row.is_none().then_some(at))
        {
            return Some(freed);
        }
        let held = self.rows.len();
        // The policy refuses a row past those it was given (an arena's span, a count).
        if held < PN && self.rows.push(None).is_ok() {
            return Some(held);
        }
        // SAFETY: the closure writes a whole row into the cell.
        let grown = unsafe {
            self.grown.grow_with(|cell| {
                cell.write(None);
            })
        }?;
        grown.checked_add(PN)
    }

    /// Every row with its index: those the policy gave, then those grown past `PN`.
    fn slots(&self) -> impl Iterator<Item = (usize, &Option<PeerRow>)> + '_ {
        self.rows.iter().enumerate().chain(
            self.grown
                .rows()
                .iter()
                .enumerate()
                .map(|(at, row)| (at.saturating_add(PN), row)),
        )
    }

    /// Row `at`: one the policy gave, or past `PN` one grown.
    fn slot(&self, at: usize) -> Option<&Option<PeerRow>> {
        match at.checked_sub(PN) {
            None => self.rows.get(at),
            Some(grown) => self.grown.rows().get(grown),
        }
    }

    /// [`Self::slot`], to write.
    fn slot_mut(&mut self, at: usize) -> Option<&mut Option<PeerRow>> {
        Self::slot_in(&mut self.rows, &mut self.grown, at)
    }

    /// Row `at` of `rows` and `grown`, the table's two parts, borrowed apart from its chains
    /// and its count so a chain is written beside its row.
    fn slot_in<'r>(
        rows: &'r mut BoundedVec<Option<PeerRow>, PN, P>,
        grown: &'r mut G::Rows<Option<PeerRow>>,
        at: usize,
    ) -> Option<&'r mut Option<PeerRow>> {
        match at.checked_sub(PN) {
            None => rows.get_mut(at),
            Some(grown_at) => grown.rows_mut().get_mut(grown_at),
        }
    }
}

impl<const PN: usize, const FN: usize, G: TableGrowth> PeerRows<PN, FN, Lent, G> {
    /// A table of `rows` rows, at most `PN`, lent by `lend` from the session's arena: none
    /// written until a peer takes it. A table of no row where the lend is refused, which `lend`
    /// keeps ([`TableLender::finish`]). The arena takes `ROW_BYTES` for each row, in one span.
    pub fn lent(lend: &mut TableLender<'_>, rows: usize) -> Self {
        Self::over(lend.table::<Option<PeerRow>, PN>(rows))
    }
}

#[cfg(feature = "alloc")]
impl<const PN: usize, const FN: usize, G: TableGrowth> PeerRows<PN, FN, OnUse, G> {
    /// A table of at most `rows` rows, held to `PN`, that takes no memory until its first peer,
    /// and then every row of the count in one allocation.
    pub fn counted(rows: usize) -> Self {
        Self::over(BoundedVec::counted(rows))
    }
}

impl<const PN: usize, const FN: usize, P: Storage, G: TableGrowth> FacePeerRows
    for PeerRows<PN, FN, P, G>
{
    fn let_go_of(&mut self, at: usize) {
        let Some(chain) = self.chain_at(at).and_then(|held| self.chains.get_mut(held)) else {
            return;
        };
        let mut walk = chain.take().map_or(NO_PEER, |chain| chain.first);
        while let Some(row) = self.slot_mut(walk as usize) {
            walk = row.as_ref().map_or(NO_PEER, |peer| peer.next);
            *row = None;
        }
    }
}

impl<const PN: usize, const FN: usize, P: Storage, G: TableGrowth> PeerRows<PN, FN, P, G> {
    /// Where among the chains the one face `face` holds lies, while the face holds a peer.
    fn chain_at(&self, face: usize) -> Option<usize> {
        self.chains
            .iter()
            .position(|chain| matches!(chain, Some(held) if held.face == face))
    }

    /// The row `id` names while it is held, the peer standing or kept for its departure untold.
    fn held(&self, id: PeerId) -> Option<&PeerRow> {
        self.slot(id.row as usize)?
            .as_ref()
            .filter(|row| row.arrival == id.arrival)
    }

    /// The row `id` names while its peer stands.
    fn row(&self, id: PeerId) -> Option<&PeerRow> {
        self.held(id).filter(|row| !row.gone())
    }

    /// A row of face `face`'s peer `facts`, last of the face's chain, which a face that holds
    /// none takes now from the free ones: `None` where every row is held, or where the face holds
    /// no chain and every chain is held.
    fn add(&mut self, face: usize, facts: PeerFacts) -> Option<PeerId>
    where
        P: SeqsGrow,
    {
        let slot = self
            .chain_at(face)
            .or_else(|| self.chains.iter().position(Option::is_none))?;
        let at = self.free_row()?;
        let row = u32::try_from(at).ok().filter(|row| *row != NO_PEER)?;
        let chain = self.chains.get_mut(slot)?;
        let free = Self::slot_in(&mut self.rows, &mut self.grown, at)?;
        self.arrivals = self.arrivals.wrapping_add(1);
        let arrival = self.arrivals;
        *free = Some(PeerRow {
            face,
            facts,
            arrival,
            next: NO_PEER,
            #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
            told: PeerTold {
                untold: Untold::new(),
                gone: false,
            },
        });
        let chain = chain.get_or_insert(PeerChain::of(face));
        match Self::slot_in(&mut self.rows, &mut self.grown, chain.last as usize) {
            Some(Some(last)) => last.next = row,
            _ => chain.first = row,
        }
        chain.last = row;
        Some(PeerId { row, arrival })
    }

    /// Take row `id` of face `face` out of the face's chain and free it, the chain freed with its
    /// last row so another face may take it: whether the row was held.
    fn free(&mut self, face: usize, id: PeerId) -> bool {
        if self.held(id).is_none_or(|row| row.face != face) {
            return false;
        }
        let Some(slot) = self.chain_at(face) else {
            return false;
        };
        let Some(Some(chain)) = self.chains.get(slot).copied() else {
            return false;
        };
        let mut before = NO_PEER;
        let mut walk = chain.first;
        while let Some(next) = self
            .slot(walk as usize)
            .and_then(Option::as_ref)
            .map(|row| row.next)
        {
            if walk == id.row {
                let Some(held_at) = self.chains.get_mut(slot) else {
                    return false;
                };
                let Some(held) = held_at.as_mut() else {
                    return false;
                };
                match Self::slot_in(&mut self.rows, &mut self.grown, before as usize) {
                    Some(Some(prior)) => prior.next = next,
                    _ => held.first = next,
                }
                if held.last == walk {
                    held.last = before;
                }
                let spent = held.first == NO_PEER;
                if let Some(freed) = Self::slot_in(&mut self.rows, &mut self.grown, walk as usize) {
                    *freed = None;
                }
                if spent {
                    *held_at = None;
                }
                return true;
            }
            before = walk;
            walk = next;
        }
        false
    }

    /// Face `face`'s held rows, standing or kept for a departure untold, in the order they came.
    fn held_chain(&self, face: usize) -> impl Iterator<Item = (PeerId, &PeerRow)> + '_ {
        let mut walk = self
            .chains
            .iter()
            .flatten()
            .find(|chain| chain.face == face)
            .map_or(NO_PEER, |chain| chain.first);
        core::iter::from_fn(move || self.step(&mut walk))
    }

    /// The held row at `*walk` with its key, and the next row of its chain in `*walk`: the one
    /// step of every walk of a face's peers, in line in each walk, whose loop it is.
    fn step(&self, walk: &mut u32) -> Option<(PeerId, &PeerRow)> {
        let row = self.slot(*walk as usize)?.as_ref()?;
        let id = PeerId {
            row: *walk,
            arrival: row.arrival,
        };
        *walk = row.next;
        Some((id, row))
    }

    /// Face `face`'s peers that stand, in the order they came.
    fn chain(&self, face: usize) -> impl Iterator<Item = (PeerId, &PeerFacts)> + '_ {
        self.held_chain(face)
            .filter(|(_, row)| !row.gone())
            .map(|(id, row)| (id, &row.facts))
    }
}

impl<
        Pl,
        S: PlaceStore<Pl>,
        const N: usize,
        M,
        const PN: usize,
        const FN: usize,
        P: Storage,
        G: TableGrowth,
    > FaceTable<Pl, S, N, M, PeerRows<PN, FN, P, G>>
{
    /// A row for peer `facts` of the face place `at` holds, last in the order its peers came: its
    /// key, `None` for a place no face holds, where every row of the peers is held, or where the
    /// face holds no peer yet and every chain of the peers is another face's.
    pub fn add_peer(&mut self, at: usize, facts: PeerFacts) -> Option<PeerId>
    where
        P: SeqsGrow,
    {
        self.kind(at)?;
        self.peers.add(at, facts)
    }

    /// The peer `id` of the face place `at` holds goes, its row freed at once, whatever its
    /// watchers were told: whether it was held there.
    pub fn drop_peer(&mut self, at: usize, id: PeerId) -> bool {
        self.peers.free(at, id)
    }

    /// The standing peer of the face place `at` holds that speaks from `addr`: what a datagram
    /// from that address is read as.
    pub fn peer_by_addr(&self, at: usize, addr: SocketAddr) -> Option<PeerId> {
        self.peers
            .chain(at)
            .find(|(_, facts)| facts.addr == addr)
            .map(|(id, _)| id)
    }

    /// What the peer `id` said of itself, while it stands.
    pub fn peer(&self, id: PeerId) -> Option<&PeerFacts> {
        self.peers.row(id).map(|row| &row.facts)
    }

    /// The face place the peer `id` is a peer of, while its row is held: while it stands, and
    /// after it went while its departure is untold, so a change of it is told with its face's.
    pub fn peer_place(&self, id: PeerId) -> Option<usize> {
        self.peers.held(id).map(|row| row.face)
    }

    /// The peers of the face place `at` holds that stand, in the order they came.
    pub fn peers_of(&self, at: usize) -> impl Iterator<Item = (PeerId, &PeerFacts)> + '_ {
        self.peers.chain(at)
    }

    /// The first peer of the face place `at` holds that stands and came after `after` (the first
    /// of all for `None`): what a walk that holds nothing between two rows resumes by, past a peer
    /// that went meanwhile, since the order a peer came in is in its key.
    pub fn next_peer_after(
        &self,
        at: usize,
        after: Option<PeerId>,
    ) -> Option<(PeerId, &PeerFacts)> {
        let from = after.map_or(0, |id| id.arrival);
        self.peers.chain(at).find(|(id, _)| id.arrival > from)
    }
}

/// What the watchers of the faces are told of the faces' peers, on the one order of the faces'
/// changes their reports stamp ([`FaceReports`]).
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<
        Pl,
        S: PlaceStore<Pl>,
        const N: usize,
        M,
        const PN: usize,
        const FN: usize,
        P: Storage,
        G: TableGrowth,
    > FaceTable<Pl, S, N, M, PeerRows<PN, FN, P, G>>
{
    /// Hold untold in the row of the standing peer `id` that it came, stamped by `reports`:
    /// whether it stands.
    pub fn peer_came(&mut self, id: PeerId, reports: &impl FaceReports) -> bool {
        let Some(row) = self.peer_row_mut(id).filter(|row| !row.told.gone) else {
            return false;
        };
        reports.came(&mut row.told.untold);
        true
    }

    /// The standing peer `id` of the face place `at` holds goes, its departure held untold,
    /// stamped by `reports`: its row stays, walked by no walk of the standing peers, until that
    /// departure is told ([`Self::take_peer_untold`]). Whether it stood there.
    pub fn depart_peer(&mut self, at: usize, id: PeerId, reports: &impl FaceReports) -> bool {
        let Some(row) = self
            .peer_row_mut(id)
            .filter(|row| row.face == at && !row.told.gone)
        else {
            return false;
        };
        reports.went(&mut row.told.untold, ());
        row.told.gone = true;
        true
    }

    /// Every standing peer of the face place `at` holds went with its face's session. Where
    /// `reports` can watch ([`FaceReports::WATCHES`]), each departure is held untold and its row
    /// kept until that is told ([`Self::depart_peer`]); where nothing can, each row is freed at
    /// once, as no departure of it would ever be told. A peer that went before is not told again.
    pub fn peers_went<F: FaceReports>(&mut self, at: usize, reports: &F) {
        loop {
            // Read as a statement of its own: the walk's borrow ends before the row is written.
            let Some(id) = self.peers_of(at).next().map(|(id, _)| id) else {
                break;
            };
            let went = if F::WATCHES {
                self.depart_peer(at, id, reports)
            } else {
                self.drop_peer(at, id)
            };
            if !went {
                break;
            }
        }
    }

    /// The peer whose first change untold is the earliest stamped, with that stamp: what the
    /// hand-out of the faces' changes merges with the faces' own by stamp.
    pub fn first_untold_peer(&self) -> Option<(u64, PeerId)> {
        self.peers
            .slots()
            .filter_map(|(at, row)| {
                let row = row.as_ref()?;
                let stamp = row.told.untold.first()?;
                let id = PeerId {
                    row: u32::try_from(at).ok()?,
                    arrival: row.arrival,
                };
                Some((stamp, id))
            })
            .min_by_key(|(stamp, _)| *stamp)
    }

    /// Take the first change untold of the peer `id`, with what the peer said of itself: a gone
    /// peer's row is freed once nothing of it is untold.
    pub fn take_peer_untold(&mut self, id: PeerId) -> Option<(UntoldChange<()>, PeerFacts)> {
        let row = self.peer_row_mut(id)?;
        let change = row.told.untold.take_first()?;
        let facts = row.facts;
        let spent = row.told.gone && row.told.untold.is_empty();
        let face = row.face;
        if spent {
            self.peers.free(face, id);
        }
        Some((change, facts))
    }

    /// The peers of the face place `at` holds as the changes taken out of their rows announced
    /// them, in the order they came ([`Untold::announced`]): a peer whose arrival is untold is not
    /// one yet, a peer that went whose departure alone is untold still is, and a peer with nothing
    /// untold is one while it stands. What a history of the faces walks.
    pub fn announced_peers_of(&self, at: usize) -> impl Iterator<Item = (PeerId, &PeerFacts)> + '_ {
        self.peers
            .held_chain(at)
            .filter(|(_, row)| match row.told.untold.announced() {
                Announced::Absent => false,
                Announced::As(_) => true,
                Announced::AsItStands => !row.told.gone,
            })
            .map(|(id, row)| (id, &row.facts))
    }

    /// The row `id` names while it is held, to write.
    fn peer_row_mut(&mut self, id: PeerId) -> Option<&mut PeerRow> {
        self.peers
            .slot_mut(id.row as usize)?
            .as_mut()
            .filter(|row| row.arrival == id.arrival)
    }
}

#[cfg(test)]
mod tests;
