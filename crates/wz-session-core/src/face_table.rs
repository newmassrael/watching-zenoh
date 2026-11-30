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
//! ([`PlaceStore`]): a span of the session's arena for each place, one after another, laid out
//! at the open and written by nothing until a face first takes the place, so a place no face takes
//! leaves its pages untouched ([`Strided::lent`]); an array of a region the build lays out
//! ([`Strided::over`]); or an allocation of its own made at the place's first use, where the
//! session's tables take their memory on use ([`Allocated`]). The kinds are a column apart from
//! the places, so a walk of the held faces reads no free place's bytes.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

use crate::bounded::{Arena, LendRefused, ARENA_ALIGN};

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

/// The value one place of the face table holds: the face's row of the session core `R` and what
/// the face's watchers are still to be told of it `T`.
pub struct FacePlace<R, T> {
    /// The face's row.
    pub row: R,
    /// The face's arrival and departure its watchers are not told yet.
    pub told: T,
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
    /// `places` places, each a span of `arena` of a value and `extra` bytes after it, rounded up to
    /// the arena's alignment, lent now whole and written by nothing here. Refused, taking nothing,
    /// when the arena has not the spans; `places` of none take nothing.
    pub fn lent(arena: &mut Arena, places: usize, extra: usize) -> Result<Self, LendRefused> {
        const {
            assert!(
                core::mem::align_of::<Pl>() <= ARENA_ALIGN,
                "a place starts on the arena's alignment"
            )
        };
        let stride = core::mem::size_of::<Pl>()
            .checked_add(extra)
            .and_then(Arena::span);
        let base = arena.lend_span(stride.and_then(|stride| stride.checked_mul(places)))?;
        Ok(Self {
            base,
            stride: stride.unwrap_or(0),
            places,
            _places: PhantomData,
        })
    }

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
        // SAFETY: `at` is short of the places, each `stride` bytes after the base inside the
        // memory the store was made over, which is not null.
        Some(unsafe { NonNull::new_unchecked(self.base.as_ptr().add(at * self.stride)).cast() })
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
/// dropped: where the session's tables take their memory on use.
#[cfg(feature = "alloc")]
pub struct Allocated<Pl> {
    places: alloc::vec::Vec<Option<NonNull<Pl>>>,
}

// SAFETY: the store holds no value, only the allocations the places lie in, which it gives back.
#[cfg(feature = "alloc")]
unsafe impl<Pl: Send> Send for Allocated<Pl> {}
// SAFETY: as `Send`.
#[cfg(feature = "alloc")]
unsafe impl<Pl: Sync> Sync for Allocated<Pl> {}

#[cfg(feature = "alloc")]
impl<Pl> Allocated<Pl> {
    /// `places` places, none made: `None` when the allocator has no room for their count.
    pub fn counted(places: usize) -> Option<Self> {
        const {
            assert!(
                core::mem::size_of::<Pl>() != 0,
                "a place of its own holds some bytes"
            )
        };
        let mut made = alloc::vec::Vec::new();
        made.try_reserve_exact(places).ok()?;
        made.resize(places, None);
        Some(Self { places: made })
    }
}

#[cfg(feature = "alloc")]
impl<Pl> Drop for Allocated<Pl> {
    fn drop(&mut self) {
        for at in self.places.iter().flatten() {
            // SAFETY: the allocation was made of `Pl`'s layout (`Self::place`) and is given back
            // once, here; the table that held a value in it dropped the value first.
            unsafe {
                alloc::alloc::dealloc(at.as_ptr().cast::<u8>(), core::alloc::Layout::new::<Pl>())
            };
        }
    }
}

// SAFETY: each place is an allocation of `Pl`'s layout of its own, made once and kept, unmoved,
// until the store is dropped.
#[cfg(feature = "alloc")]
unsafe impl<Pl> PlaceStore<Pl> for Allocated<Pl> {
    fn places(&self) -> usize {
        self.places.len()
    }

    fn place(&mut self, at: usize) -> Option<NonNull<Pl>> {
        let place = self.places.get_mut(at)?;
        if let Some(made) = *place {
            return Some(made);
        }
        // SAFETY: `Pl` has some bytes (`Self::counted`), so its layout is not of zero size.
        let made = NonNull::new(unsafe { alloc::alloc::alloc(core::alloc::Layout::new::<Pl>()) })?
            .cast::<Pl>();
        *place = Some(made);
        Some(made)
    }

    fn made(&self, at: usize) -> Option<NonNull<Pl>> {
        self.places.get(at).copied().flatten()
    }
}

/// The table of the session's faces: at most `N` places of the store `S`, each holding a face's
/// value `Pl` while its kind is set, and `M`, what makes the value of a place as a face takes it
/// (the session's maker of each face's row). See the module.
pub struct FaceTable<Pl, S: PlaceStore<Pl>, const N: usize, M = ()> {
    kinds: [Option<FaceKind>; N],
    store: S,
    maker: M,
    /// The table owns the value of each held place.
    _values: PhantomData<Pl>,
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
    /// taken ([`Self::take`]). Places past `N` are never held.
    pub fn made_by(store: S, maker: M) -> Self {
        Self {
            kinds: [None; N],
            store,
            maker,
            _values: PhantomData,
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
        self.store.places().min(N)
    }

    /// The kind of face place `at` holds, `None` for a free place or one past the places.
    pub fn kind(&self, at: usize) -> Option<FaceKind> {
        self.kinds.get(at).copied().flatten()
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
        let slot = self.kinds.get_mut(at)?;
        if slot.is_some() {
            return None;
        }
        let place = self.store.place(at)?;
        // SAFETY: the store's contract: the place is valid for writes of a `Pl`, aligned, and no
        // value lies there (its kind is not set), so it is handed out as uninitialised.
        make(
            unsafe { &mut *place.as_ptr().cast::<MaybeUninit<Pl>>() },
            &mut self.maker,
        );
        *slot = Some(kind);
        // SAFETY: the caller's contract: `make` wrote the value whole; it is borrowed as the table.
        Some(unsafe { &mut *place.as_ptr() })
    }

    /// The value of the face place `at` holds.
    pub fn get(&self, at: usize) -> Option<&Pl> {
        self.kind(at)?;
        // SAFETY: a held place holds a whole value (`Self::take`), borrowed as the table.
        self.store.made(at).map(|at| unsafe { &*at.as_ptr() })
    }

    /// The value of the face place `at` holds, to write.
    pub fn get_mut(&mut self, at: usize) -> Option<&mut Pl> {
        self.kind(at)?;
        // SAFETY: as `Self::get`, borrowed alone as the table is.
        self.store.made(at).map(|at| unsafe { &mut *at.as_ptr() })
    }

    /// The face of place `at` goes: its value is dropped where it lies and the place is free.
    /// Whether the place held one.
    pub fn let_go(&mut self, at: usize) -> bool {
        let Some(slot) = self.kinds.get_mut(at) else {
            return false;
        };
        if slot.take().is_none() {
            return false;
        }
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
    pub fn split_mut(&mut self, at: usize) -> Option<(&mut Pl, Beside<'_, Pl, S, N>)> {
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

    /// The held places, in place order, each with its kind.
    pub fn taken(&self) -> impl Iterator<Item = (usize, FaceKind)> + '_ {
        self.kinds
            .iter()
            .take(self.places())
            .enumerate()
            .filter_map(|(at, kind)| kind.map(|kind| (at, kind)))
    }
}

/// The values of the places a table holds beside one of them ([`FaceTable::split_mut`]), in place
/// order.
pub struct Beside<'a, Pl, S, const N: usize> {
    kinds: &'a [Option<FaceKind>; N],
    store: &'a S,
    at: usize,
    next: usize,
    _values: PhantomData<&'a Pl>,
}

impl<Pl, S, const N: usize> Clone for Beside<'_, Pl, S, N> {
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

impl<'a, Pl: 'a, S: PlaceStore<Pl>, const N: usize> Iterator for Beside<'a, Pl, S, N> {
    type Item = &'a Pl;

    fn next(&mut self) -> Option<&'a Pl> {
        let places = self.store.places().min(N);
        while self.next < places {
            let at = self.next;
            self.next += 1;
            if at == self.at || self.kinds[at].is_none() {
                continue;
            }
            if let Some(place) = self.store.made(at) {
                // SAFETY: a held place holds a whole value; it is not the place the split hands
                // out to write, and the table is borrowed for `'a`.
                return Some(unsafe { &*place.as_ptr() });
            }
        }
        None
    }
}

impl<Pl, S: PlaceStore<Pl>, const N: usize, M> Drop for FaceTable<Pl, S, N, M> {
    fn drop(&mut self) {
        for at in 0..N {
            self.let_go(at);
        }
    }
}

#[cfg(test)]
mod tests;
