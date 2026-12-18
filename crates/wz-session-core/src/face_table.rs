// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's table of faces: one place for each face the session may hold at once, each place
//! holding the face's value (a peer's row, `crate::peer_row::PeerRow`, in a session's engine)
//! and, beside it, the kind of face the place holds ([`FaceKind`]), `None` for a free place.
//!
//! A face's value is many kilobytes and is written where it lies, never moved: a place is handed
//! to its maker uninitialised ([`FaceTable::take`]) and the value is dropped where it lies when
//! the face goes ([`FaceTable::let_go`]). Where the places lie is the store's
//! ([`PlaceStore`]): places a stride apart, in spans of the session's arena or in an array of a
//! region the build lays out, written by nothing until a face first takes the place, so a place no
//! face takes leaves its pages untouched ([`Strided::over`]); or an allocation of its own made at
//! the place's first use, where the session's tables take their memory on use (`Allocated`).
//! The table's places fall in two ranges ([`PeerRanges`]): the links' first, from the dial role's,
//! then the groups', each range a store of its own whose places hold its kind of row, so a link's
//! row holds nothing of a group and a group's nothing of a link.
//! The kinds are a column apart from the places, so a walk of the held faces reads no free place's
//! bytes, and the column ends at the last place held, so a walk costs what the table holds and not
//! the faces the build has places for, a thousand of them in a build of zenoh's bounds.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::net::SocketAddr;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::PlacedRows;
#[cfg(feature = "alloc")]
use crate::bounded::{BoundedVec, OnUse};
use crate::session_zid::SessionZid;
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
    /// A group the session joined, whose members are the rows of its member table.
    Group,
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
    /// endpoint's refusal is the one the session ends with.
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

/// The store of a range that has no places: a table's groups' range where the build joins no group.
pub struct NoPlaces;

// SAFETY: no place is ever handed out.
unsafe impl<Pl> PlaceStore<Pl> for NoPlaces {
    fn places(&self) -> usize {
        0
    }

    fn place(&mut self, _at: usize) -> Option<NonNull<Pl>> {
        None
    }

    fn made(&self, _at: usize) -> Option<NonNull<Pl>> {
        None
    }
}

/// Which range a place of a face table lies in, and its place within that range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerAt {
    /// A link's row, the `n`th of the links' range (the dial role's is the first).
    Link(usize),
    /// A group's row, the `n`th of the groups' range.
    Group(usize),
}

/// The two ranges of a face table's places: `links` places of the links' rows from the first,
/// then `groups` places of the groups' rows. A place's number is its range's offset plus its place
/// in the range, so one number names a face of either kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerRanges {
    links: usize,
    groups: usize,
}

impl PeerRanges {
    /// The ranges of `links` links' places and `groups` groups' places after them.
    pub const fn new(links: usize, groups: usize) -> Self {
        Self { links, groups }
    }

    /// The places of the links' range.
    pub const fn links(&self) -> usize {
        self.links
    }

    /// The places of the groups' range.
    pub const fn groups(&self) -> usize {
        self.groups
    }

    /// The range place `at` lies in and its place there: `None` past both ranges.
    pub const fn at(&self, at: usize) -> Option<PeerAt> {
        if at < self.links {
            return Some(PeerAt::Link(at));
        }
        let group = at - self.links;
        if group < self.groups {
            Some(PeerAt::Group(group))
        } else {
            None
        }
    }

    /// The place of the table the `group`th place of the groups' range is: `None` past it.
    pub const fn group_place(&self, group: usize) -> Option<usize> {
        if group < self.groups {
            Some(self.links + group)
        } else {
            None
        }
    }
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
            unsafe { wz_heap::give_block(at.cast::<u8>(), core::alloc::Layout::new::<Pl>()) };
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
        let made = wz_heap::take_block(core::alloc::Layout::new::<Pl>(), false)?.cast::<Pl>();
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

/// The table of the session's faces: at most `N` places, the links' range of the store `S`, each
/// holding a link's value `Pl` while its kind is set, then the groups' range of the store `G`, each
/// holding a group's value `GPl` while its kind is set ([`PeerRanges`]); `M`, what makes the value
/// of a link's place as a face takes it (the session's maker of each face's row). See the module.
// `repr(C)`, the kinds last: every field the table's code reads lies at the same offset for every
// `N`, which only the kinds' storage is sized by (R4800: a capacity is data, not code).
#[repr(C)]
pub struct FaceTable<
    Pl,
    S: PlaceStore<Pl>,
    const N: usize,
    M = (),
    GPl = (),
    G: PlaceStore<GPl> = NoPlaces,
> {
    store: S,
    maker: M,
    /// The places of the groups' range, after the links'.
    groups: G,
    /// The table owns the value of each held place.
    _values: PhantomData<(Pl, GPl)>,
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

impl<Pl, S: PlaceStore<Pl>, const N: usize, M> FaceTable<Pl, S, N, M> {
    /// A table of the places `store` has, none held, whose values `maker` makes as each place is
    /// taken ([`Self::take`]), and no groups' range. Places past `N` are never held. Made as
    /// [`Self::write_in`] makes one and moved out: a table kept in a place of its own is written
    /// there instead.
    pub fn made_by(store: S, maker: M) -> Self {
        let mut table = MaybeUninit::<Self>::uninit();
        // SAFETY: the place is a whole table's, aligned, and holds nothing; written whole, it is
        // read out once.
        unsafe {
            Self::write_in(NonNull::from(&mut table).cast(), store, maker);
            table.assume_init()
        }
    }

    /// Write at `place` a table of the places `store` has, none held, whose values `maker` makes
    /// as each place is taken ([`Self::take`]). The column of the places' kinds is made where it
    /// lies, with no row, so no frame holds it and the code that makes it is the same whatever `N`
    /// is. Places past `N` are never held.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it; what it held is overwritten
    /// without being dropped.
    pub unsafe fn write_in(place: NonNull<Self>, store: S, maker: M) {
        // SAFETY: the caller's contract.
        unsafe { Self::write_ranged_in(place, store, NoPlaces, maker) }
    }
}

impl<Pl, S: PlaceStore<Pl>, const N: usize, M, GPl, G: PlaceStore<GPl>>
    FaceTable<Pl, S, N, M, GPl, G>
{
    /// Write at `place` a table of the links' places `store` has and the groups' places `groups`
    /// has after them, none held, as [`FaceTable::write_in`] writes one of the links' alone. Places
    /// past `N` are never held.
    ///
    /// # Safety
    /// As [`FaceTable::write_in`].
    pub unsafe fn write_ranged_in(place: NonNull<Self>, store: S, groups: G, maker: M) {
        let at = place.as_ptr();
        // SAFETY: the caller's contract: each field of the place is valid for writes and aligned,
        // not null as it lies inside the place, and is written once, whole.
        unsafe {
            PlacedRows::init_at(NonNull::new_unchecked(addr_of_mut!((*at).kinds)));
            addr_of_mut!((*at).store).write(store);
            addr_of_mut!((*at).maker).write(maker);
            addr_of_mut!((*at).groups).write(groups);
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

    /// How many places the links' range has: the places a link's face takes, from the first.
    pub fn places(&self) -> usize {
        self.store.places().min(self.kinds.room())
    }

    /// The table's two ranges: the links' places, then the groups' places the column has room for
    /// after them.
    pub fn ranges(&self) -> PeerRanges {
        let links = self.places();
        PeerRanges::new(
            links,
            self.groups
                .places()
                .min(self.kinds.room().saturating_sub(links)),
        )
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
        match self.ranges().at(at) {
            Some(PeerAt::Link(link)) => {
                if let Some(place) = self.store.made(link) {
                    // SAFETY: the place held a whole value, whose kind was set until now, and
                    // nothing reaches it after this.
                    unsafe { core::ptr::drop_in_place(place.as_ptr()) };
                }
            }
            Some(PeerAt::Group(group)) => {
                if let Some(place) = self.groups.made(group) {
                    // SAFETY: as a link's.
                    unsafe { core::ptr::drop_in_place(place.as_ptr()) };
                }
            }
            None => {}
        }
        true
    }

    /// Take the free `group`th place of the groups' range for a group, its value written there by
    /// `make`, and lend the value: `None`, with `make` not run, for a place held or past the range,
    /// or one the store has no room to make.
    ///
    /// # Safety
    /// `make` writes the place it is handed whole.
    pub unsafe fn take_group(
        &mut self,
        group: usize,
        make: impl FnOnce(&mut MaybeUninit<GPl>),
    ) -> Option<&mut GPl> {
        let at = self.ranges().group_place(group)?;
        if self.kind(at).is_some() {
            return None;
        }
        let place = self.groups.place(group)?;
        // SAFETY: the store's contract: the place is valid for writes of a `GPl`, aligned, and no
        // value lies there (no group took it), so it is handed out as uninitialised.
        make(unsafe { &mut *place.as_ptr().cast::<MaybeUninit<GPl>>() });
        self.kinds.make_to(at.saturating_add(1), |_| None);
        if let Some(slot) = self.kinds.get_mut(at) {
            *slot = Some(FaceKind::Group);
        }
        // SAFETY: `make` wrote the value whole (the caller's contract); borrowed as the table.
        Some(unsafe { &mut *place.as_ptr() })
    }

    /// The store of the groups' range, which reaches a group's whole row where its places are the
    /// rows' locked parts (`crate::peer_row::RowPlaces::row`).
    pub fn group_store(&self) -> &G {
        &self.groups
    }

    /// The value the `group`th place of the groups' range holds.
    pub fn group(&self, group: usize) -> Option<&GPl> {
        self.kind(self.ranges().group_place(group)?)?;
        // SAFETY: a held place holds a whole value (`Self::take_group`), borrowed as the table.
        self.groups.made(group).map(|at| unsafe { &*at.as_ptr() })
    }

    /// The value the `group`th place of the groups' range holds, to write.
    pub fn group_mut(&mut self, group: usize) -> Option<&mut GPl> {
        self.kind(self.ranges().group_place(group)?)?;
        // SAFETY: as `Self::group`, borrowed alone as the table is.
        self.groups
            .made(group)
            .map(|at| unsafe { &mut *at.as_ptr() })
    }

    /// The group of the `group`th place of the groups' range goes: its value is dropped where it
    /// lies and the place is free. Whether a group went.
    pub fn let_go_group(&mut self, group: usize) -> bool {
        match self.ranges().group_place(group) {
            Some(at) => self.release(at),
            None => false,
        }
    }

    /// The values of the groups' range's held places, to read, in place order, each with its
    /// place in the range.
    pub fn held_groups(&self) -> impl Iterator<Item = (usize, &GPl)> + '_ {
        (0..self.ranges().groups()).filter_map(move |group| Some((group, self.group(group)?)))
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

    // Inlined into the walk that reads what each place holds, which is out of line itself (the
    // engines' walks of their faces and of their rows): the step is `next_held`, one body.
    #[inline]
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

    // Inlined, as `Held::next` is.
    #[inline]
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

impl<Pl, S: PlaceStore<Pl>, const N: usize, M, GPl, G: PlaceStore<GPl>> Drop
    for FaceTable<Pl, S, N, M, GPl, G>
{
    fn drop(&mut self) {
        // To the last place held, not to `N`: one walk whatever the capacity. The dial role's
        // place goes here and nowhere else.
        for at in 0..self.kinds.len() {
            self.release(at);
        }
    }
}

/// What a member of a group said of itself as it came: its zid, the address it speaks from and
/// what it is, as a row of the faces names it to the watchers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerFacts {
    /// The peer's zid.
    pub zid: SessionZid,
    /// The address the peer speaks from.
    pub addr: SocketAddr,
    /// What the peer is.
    pub whatami: WhatAmI,
}

#[cfg(test)]
mod tests;
