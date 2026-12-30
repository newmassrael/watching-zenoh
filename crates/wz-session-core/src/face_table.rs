// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's table of faces: one place for each face the session may hold at once, each place
//! holding the face's value (a peer's row, `crate::peer_row::PeerRow`, in a session's engine)
//! and, beside it, the kind of face the place holds ([`FaceKind`]), `None` for a free place.
//!
//! A face's value is many kilobytes and is written where it lies, never moved: a place is handed
//! to its maker uninitialised ([`FaceTable::take`]) and the value is dropped where it lies when
//! the face goes ([`FaceTable::let_go`]). Where the places lie is the store's
//! ([`PlaceStore`]): in a session's engine each place is the locked part of its peer's row
//! (`crate::peer_row::PeerRow::locked_places`), wherever the row lies; or places a stride apart, written by
//! nothing until a face first takes the place, so a place no face takes leaves its pages untouched
//! ([`Strided::over`]).
//! Beside its places the table holds the store of the session's groups' rows
//! ([`FaceTable::group_store`]), reached as the table is borrowed: a group's face takes a place
//! like any face ([`FaceKind::Group`]), and what the group alone has lies in its row of that store,
//! which its owner makes and drops.
//! The kinds are a column apart from the places, so a walk of the held faces reads no free place's
//! bytes, and the column ends at the last place held, so a walk costs what the table holds and not
//! the faces the build has places for, a thousand of them in a build of zenoh's bounds.

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::net::SocketAddr;
use core::ptr::{addr_of_mut, NonNull};

use crate::bounded::{PlacedRows, ZeroOption};
use crate::session_zid::SessionZid;
use crate::transport_refusal::{EndpointAt, EndpointRefusal, Refusal, TransportRefusal};
use crate::WhatAmI;
#[cfg(feature = "call-cause")]
use wz_link_cause::LinkCause;

/// What a place of the face table holds: the dial role's face, a face whose link was taken from a
/// listener, a face attached to a link the program handed the session, or a group the session
/// joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceKind {
    /// The dial role's face, at the first place of a session that dials.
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
    /// Why the last endpoint the life tried came to no link, the endpoint named by its row: what
    /// the session ends with when the life ends it, handed out once by the look that ends it.
    pub refusal: ZeroOption<TransportRefusal>,
    /// Why the endpoint the life tried came to no link, until the next look of the life counts it
    /// in the endpoint's own record (`crate::endpoint_tries`): the word of its cause, zero for
    /// none.
    #[cfg(feature = "call-cause")]
    pub uncounted: u64,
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

crate::zero_empty!(FaceUp {
    refusal,
    #[cfg(feature = "call-cause")]
    uncounted,
    #[cfg(all(
        feature = "face-departures",
        feature = "alloc",
        target_has_atomic = "ptr"
    ))]
    names,
});

impl FaceUp {
    /// Keep why `endpoint` came to no link, `why`, in place of what was kept before: the last
    /// endpoint's refusal is the one the session ends with.
    pub fn keep(&mut self, endpoint: EndpointAt, why: Refusal) {
        self.keep_told(EndpointRefusal::new(endpoint, why));
    }

    /// [`Self::keep`] of `refused`, whatever it is told as.
    fn keep_told(&mut self, refused: EndpointRefusal) {
        let lost = matches!(refused.why, Refusal::LinkLost);
        // Every endpoint that came to no link is kept here, in each engine, so the library's log
        // is told of it here; a lost link was told of with its cause where it ended. Told by its
        // row and its cause's word: the refusal's text is the door's to write.
        if !lost {
            let (list, row) = refused.endpoint.row();
            crate::diag_warn!(
                target: crate::diag::LINK_TARGET,
                "{list} {row}: {}",
                refused.told()
            );
        }
        // A link that was up and went is no try that came to none.
        #[cfg(feature = "call-cause")]
        if !lost {
            self.uncounted = refused.cause.to_bits();
        }
        #[cfg(not(feature = "call-cause"))]
        self.refusal.put(TransportRefusal::Unreachable(refused));
        #[cfg(feature = "call-cause")]
        {
            let before = self.refusal.take();
            self.keep_after(before, refused);
        }
    }

    /// Keep `refused`, told by what `before`, kept until now, was answered where it was answered
    /// nothing itself ([`EndpointRefusal::or_answered`]).
    #[cfg(feature = "call-cause")]
    fn keep_after(&mut self, before: Option<TransportRefusal>, refused: EndpointRefusal) {
        let refused = match &before {
            Some(TransportRefusal::Unreachable(before)) => refused.or_answered(before),
            _ => refused,
        };
        self.refusal.put(TransportRefusal::Unreachable(refused));
    }

    /// [`Self::keep`] for a handshake that ended for `why`, told as `cause`: what the link was told
    /// of the end, read before the link went.
    #[cfg(feature = "call-cause")]
    pub fn keep_ended(&mut self, endpoint: EndpointAt, why: Refusal, cause: LinkCause) {
        self.keep_told(EndpointRefusal::new(endpoint, why).told_as(cause));
        self.uncounted = cause.to_bits();
    }

    /// Keep `why`, which names its endpoint, as [`Self::keep`] keeps one: a group's join the stack
    /// refused, or a link whose session was not made.
    pub fn keep_refused(&mut self, why: TransportRefusal) {
        #[cfg(feature = "call-cause")]
        {
            self.uncounted = why.link_cause().to_bits();
        }
        self.refusal.put(why);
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

/// A store of no places: a table's groups' store where the build joins no group.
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

/// The table of the session's faces: at most `N` places of the store `S`, each holding a face's
/// value `Pl` while its kind is set, and the store `G` of the groups' rows `GPl`, which no place
/// holds and the table never drops; `M`, what makes the value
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
    /// The store of the groups' rows, reached as the table is borrowed.
    groups: G,
    /// The table owns the value of each held place, and none of the groups' store's.
    _values: PhantomData<(Pl, fn() -> GPl)>,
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
    /// taken ([`Self::take`]), and no groups' store. Places past `N` are never held. Made as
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
    /// Write at `place` a table of the places `store` has, none held, beside the groups' store
    /// `groups`, as [`FaceTable::write_in`] writes one with no groups' store. Places past `N` are
    /// never held.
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

    /// How many places the table has, held or free.
    pub fn places(&self) -> usize {
        self.store.places().min(self.kinds.room())
    }

    /// The kind of face place `at` holds, `None` for a free place or one past the places.
    pub fn kind(&self, at: usize) -> Option<FaceKind> {
        self.kinds.get(at).copied().flatten()
    }

    /// The first place no face holds, where the next face taken goes: `None` where every place is
    /// held. The dial role's face holds the first of a session that dials from its open on, so no
    /// other face is given it there.
    pub fn first_free_place(&self) -> Option<usize> {
        (0..self.places()).find(|&at| self.kind(at).is_none())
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
        if self.kind(at).is_some() || at >= self.kinds.room() {
            return None;
        }
        let place = self.store.place(at)?;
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
        Some(unsafe { &mut *place.as_ptr() })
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

    /// Every face goes, the dial role's too: each value is dropped where it lies, as the
    /// table's drop does. What a session lets go of before the rows its places lie in go.
    pub fn let_go_all(&mut self) {
        // To the last place held, not to `N`: one walk whatever the capacity.
        for at in 0..self.kinds.len() {
            self.release(at);
        }
    }

    /// Lay the table over the places of `store` in place of the store's it was over, while
    /// no place is held: the store it was over, or `store` handed back where a place is held.
    pub fn replace_store(&mut self, store: S) -> Result<S, S> {
        if self.kinds.iter().any(Option::is_some) {
            return Err(store);
        }
        Ok(core::mem::replace(&mut self.store, store))
    }

    /// Lay the groups' store over the rows of `groups` in place of the one it was over, which is
    /// handed back: what an open does once the groups' rows are made, after the table. No place
    /// holds a group's row, so none is let go of.
    pub fn replace_group_store(&mut self, groups: G) -> G {
        core::mem::replace(&mut self.groups, groups)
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
        if let Some(place) = self.store.made(at) {
            // SAFETY: the place held a whole value, whose kind was set until now, and nothing
            // reaches it after this.
            unsafe { core::ptr::drop_in_place(place.as_ptr()) };
        }
        true
    }

    /// The store of the groups' rows, borrowed as the table is.
    pub fn group_store(&self) -> &G {
        &self.groups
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
        self.held_places_from(0)
    }

    /// [`Self::held_places`] from place `from` on: what a walk that let go of the table and goes
    /// on where it stood reads.
    pub fn held_places_from(&self, from: usize) -> Held<'_, Pl, S> {
        Held {
            kinds: &self.kinds,
            store: &self.store,
            next: from,
            _values: PhantomData,
        }
    }

    /// `read` each value of a held place, in place order, with its place: [`Self::held_places`]
    /// whole, its step in the caller's own loop and no call made for it.
    #[inline(always)]
    pub fn each_held<'a>(&'a self, mut read: impl FnMut(usize, &'a Pl))
    where
        Pl: 'a,
    {
        for (at, kind) in self.kinds.iter().enumerate() {
            if kind.is_none() {
                continue;
            }
            if let Some(place) = self.store.made(at) {
                // SAFETY: a held place holds a whole value (`Self::take`), borrowed as the table is.
                read(at, unsafe { &*place.as_ptr() });
            }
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
        // The dial role's place goes here, or where the session lets every face go first.
        self.let_go_all();
    }
}

/// One member of a group: its zid, the address it speaks from and what it is, the three facts
/// upstream's multicast `TransportPeer` gives a node's adminspace
/// (`io/zenoh-transport/src/multicast/transport.rs` @
/// `pub(super) fn get_peers(&self) -> Vec<TransportPeer> {`). The group's member table lists its
/// members so, an arrival names the member so, and a row of the faces names it so to the watchers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerFacts {
    /// The peer's zid.
    pub zid: SessionZid,
    /// The address the peer's datagrams come from, by which the member table finds it, and which
    /// upstream records as the member's locator, the `dst` of its one link.
    pub addr: SocketAddr,
    /// What the peer is.
    pub whatami: WhatAmI,
}

#[cfg(test)]
mod tests;
