// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One value placed in a span of a session's arena, owned by one `Placed` and reached by
//! `PlacedRef` handles that count nothing (docs/c-abi-architecture.md, P3: one owner, no
//! reference counting inside a session).
//!
//! The value lies where the arena lent it for as long as its owner lives, so moving the owner
//! moves no byte of it and a handle taken once stays good. The owner drops the value where it lies;
//! the arena's memory goes back after it, with the arena.

use core::marker::PhantomData;
use core::ops::Deref;
use core::ptr::NonNull;

use crate::bounded::{Arena, At, Laid, LendRefused, TableLender, ARENA_ALIGN};

/// One value of `T` in a span of an [`Arena`], owned here: dropped where it lies when this is.
pub struct Placed<T> {
    at: NonNull<T>,
    _owns: PhantomData<T>,
}

// SAFETY: `Placed` owns its `T` as a `Box` does; only the place differs.
unsafe impl<T: Send> Send for Placed<T> {}
// SAFETY: as `Send`: a shared `Placed` hands out only `&T`.
unsafe impl<T: Sync> Sync for Placed<T> {}

impl<T> Placed<T> {
    /// The value, to change before any handle of it is shared ([`Self::share`]).
    pub fn get_mut(&mut self) -> &mut T {
        // SAFETY: `at` holds a whole `T` this owner owns, and `&mut self` is the one way to it
        // but the handles, which `share`'s caller keeps from being used meanwhile.
        unsafe { self.at.as_mut() }
    }

    /// Where the value lies, as this owner reaches it: what the holder of its memory gives back
    /// once the owner is dropped, which a pointer read from a borrow of the value cannot.
    pub fn lies_at(&self) -> NonNull<T> {
        self.at
    }

    /// A handle of the value that counts nothing: a shared borrow of it whose lifetime the caller
    /// answers for, where the compiler cannot.
    ///
    /// # Safety
    /// For this handle and every copy of it, on whichever thread:
    /// - none is dereferenced once this owner is dropped: a value that holds one may be dropped
    ///   later only if its drop does not dereference it;
    /// - none is dereferenced while a reference [`Self::get_mut`] gave is in use, and no such
    ///   reference is taken while one dereferenced is.
    pub unsafe fn share(&self) -> PlacedRef<T> {
        PlacedRef { at: self.at }
    }

    /// The owner of the value `write` writes at `at`, a place in memory another owner holds (a
    /// field of a session's region) rather than a span an arena lends: a value of kilobytes is
    /// built where it is to lie, and dropped there when this is, the memory staying its holder's.
    ///
    /// # Safety
    /// `at` is aligned and valid for writes of one `T`, which `write` writes whole; nothing else
    /// drops the value or reaches it but through this owner and its handles; and the memory stays,
    /// unmoved, until after this owner is dropped.
    pub unsafe fn written_at(at: NonNull<T>, write: impl FnOnce(*mut T)) -> Self {
        write(at.as_ptr());
        Self {
            at,
            _owns: PhantomData,
        }
    }
}

/// A span of an [`Arena`] lent for one `T`, nothing written in it yet ([`Arena::vacant`]): what a
/// maker reserves while what it would write the value from is still its own, and fills once nothing
/// after it can refuse ([`Self::fill`]). It owns nothing: a span left vacant stays lent, unwritten,
/// until the arena goes.
pub struct Vacant<T> {
    at: NonNull<T>,
}

impl<T> Vacant<T> {
    /// The owner of the value `write` writes in the span, dropped there when the owner is.
    ///
    /// # Safety
    /// `write` writes a whole valid `T` at the pointer it is given, which is aligned for `T` and
    /// valid for writes of one.
    pub unsafe fn fill(self, write: impl FnOnce(*mut T)) -> Placed<T> {
        write(self.at.as_ptr());
        Placed {
            at: self.at,
            _owns: PhantomData,
        }
    }
}

impl<T> Deref for Placed<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: `at` holds a whole `T` for as long as this owner lives.
        unsafe { self.at.as_ref() }
    }
}

impl<T> Drop for Placed<T> {
    fn drop(&mut self) {
        // SAFETY: `at` holds a whole `T` this owner owns, dropped here once; no handle is used
        // after this (`Self::share`).
        unsafe { core::ptr::drop_in_place(self.at.as_ptr()) };
    }
}

/// A handle of a [`Placed`] value: a shared borrow whose lifetime is its owner's, which the
/// maker of the handle answers for ([`Placed::share`]). Of a part of the value, or of the value
/// as a trait it implements, too ([`Self::map`]).
pub struct PlacedRef<T: ?Sized> {
    at: NonNull<T>,
}

// SAFETY: a handle hands out only `&T`, as a `&T` sent or shared would.
unsafe impl<T: Sync + ?Sized> Send for PlacedRef<T> {}
// SAFETY: as `Send`.
unsafe impl<T: Sync + ?Sized> Sync for PlacedRef<T> {}

impl<T: ?Sized> PlacedRef<T> {
    /// A handle of a value that stands for the rest of the program, which no owner drops.
    pub fn of_static(value: &'static T) -> Self {
        Self {
            at: NonNull::from(value),
        }
    }

    /// A handle of the value at `at`, which its holder keeps there in place of a [`Placed`]
    /// owner: a field of a value that lies where it was written for as long as it lives, reached
    /// by another part of that value.
    ///
    /// # Safety
    /// For this handle and every copy of it, on whichever thread: none is dereferenced before a
    /// whole `T` lies at `at`, nor once the value there is moved or dropped; and none is
    /// dereferenced while a `&mut` of the value is in use, nor such a reference taken while one
    /// dereferenced is.
    pub unsafe fn of_place(at: NonNull<T>) -> Self {
        Self { at }
    }

    /// A handle of what `part` borrows of the value: a field of it, or the value as a trait it
    /// implements. What `part` answers lies in the value or lives longer, as its signature binds
    /// it, so the handle is good for as long as this one is.
    pub fn map<U: ?Sized>(self, part: impl FnOnce(&T) -> &U) -> PlacedRef<U> {
        PlacedRef {
            at: NonNull::from(part(&*self)),
        }
    }
}

impl<T: ?Sized> core::borrow::Borrow<T> for PlacedRef<T> {
    fn borrow(&self) -> &T {
        self
    }
}

impl<T: core::fmt::Debug + ?Sized> core::fmt::Debug for PlacedRef<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: ?Sized> Clone for PlacedRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for PlacedRef<T> {}

impl<T: ?Sized> Deref for PlacedRef<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the owner outlives every use of its handles (`Placed::share`).
        unsafe { self.at.as_ref() }
    }
}

impl Arena {
    /// Place `value` in the next span of the arena, owned by what is handed back. Refused, taking
    /// nothing and dropping `value`, past what is left.
    pub fn place<T>(&mut self, value: T) -> Result<Placed<T>, LendRefused> {
        // SAFETY: the closure writes a whole `T`.
        unsafe { self.place_with(|at: *mut T| at.write(value)) }
    }

    /// Place a value `write` writes where it is to lie, in the next span of the arena: a value of
    /// kilobytes is built there, never in a frame. Refused, taking nothing and calling nothing,
    /// past what is left.
    ///
    /// # Safety
    /// `write` writes a whole valid `T` at the pointer it is given, which is aligned for `T` and
    /// valid for writes of one.
    pub unsafe fn place_with<T>(
        &mut self,
        write: impl FnOnce(*mut T),
    ) -> Result<Placed<T>, LendRefused> {
        let vacant = self.vacant::<T>()?;
        // SAFETY: the caller's contract, handed on.
        Ok(unsafe { vacant.fill(write) })
    }

    /// The next span of the arena, lent for one `T` and left unwritten ([`Vacant`]). Refused,
    /// taking nothing, past what is left.
    pub fn vacant<T>(&mut self) -> Result<Vacant<T>, LendRefused> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ARENA_ALIGN,
                "a placed value asks for more alignment than an arena's spans start on"
            )
        };
        // A table of one row, lent through the lender's one body and refused as it refuses it.
        let mut lend = TableLender::new(self);
        let (start, _) = lend.lend_stride(1, 1, core::mem::size_of::<T>());
        lend.finish()?;
        Ok(Vacant {
            at: start.cast::<T>(),
        })
    }
}

impl Laid {
    /// The span at `at` its plan laid out for one `T`, left unwritten ([`Vacant`]).
    pub fn vacant<T>(&self, at: At) -> Vacant<T> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ARENA_ALIGN,
                "a placed value asks for more alignment than an arena's spans start on"
            )
        };
        Vacant {
            at: self.span(at, core::mem::size_of::<T>()).cast::<T>(),
        }
    }
}

/// The place `at`, made for an `S`, as one of a `D` no longer and no more aligned: a `D` of the
/// same type but for its lifetimes, say, whose place is kept past the borrows its value is of.
#[inline(always)]
pub fn place_within<S, D>(at: &mut core::mem::MaybeUninit<S>) -> &mut core::mem::MaybeUninit<D> {
    const {
        assert!(
            core::mem::size_of::<D>() <= core::mem::size_of::<S>()
                && core::mem::align_of::<D>() <= core::mem::align_of::<S>(),
            "the place does not hold the value"
        )
    };
    // SAFETY: as long and as aligned as the check above says, borrowed for as long as `at` is, and
    // neither place promises that a value lies there.
    unsafe { &mut *core::ptr::from_mut(at).cast() }
}

/// A place that holds nothing yet, lent to the making of a value that is to lie there (a link's
/// records in its owner's row, a link's parameters in its kernel), which writes it whole there
/// ([`Self::write`]) rather than handing it back by value through its frames.
pub struct ValuePlace<'r, D>(&'r mut core::mem::MaybeUninit<D>);

impl<'r, D> ValuePlace<'r, D> {
    /// The place `at`, which holds nothing.
    #[inline(always)]
    pub fn new(at: &'r mut core::mem::MaybeUninit<D>) -> Self {
        Self(at)
    }

    /// `value` written whole at the place.
    #[inline(always)]
    pub fn write(self, value: D) -> ValueWritten<'r, D> {
        ValueWritten::at(self.0.write(value))
    }

    /// The place of the part of the value `part` addresses, to write before the rest of it: a part
    /// whose making may refuse the whole. What is written there is its owner's
    /// ([`ValueWritten`]) until it is kept, just before the rest is written round it
    /// ([`Self::write_with`]); whole, it goes with the value.
    ///
    /// # Safety
    /// `part` answers the address of a field of the value it is given, and reads nothing.
    #[inline(always)]
    pub unsafe fn part<P>(&mut self, part: impl FnOnce(*mut D) -> *mut P) -> ValuePlace<'_, P> {
        // SAFETY: a field of the place lent here, as the caller answers, aligned for its type and
        // reached by nothing else while the borrow of the whole stands; it may hold nothing.
        ValuePlace(unsafe { &mut *part(self.0.as_mut_ptr()).cast::<core::mem::MaybeUninit<P>>() })
    }

    /// The value `write` writes at the place part by part (`write_fields!`), where a value of it
    /// would lie in the frame of its making and be moved here from there.
    ///
    /// # Safety
    /// `write` writes a whole valid `D` at the pointer it is given, which is aligned for `D` and
    /// valid for writes of one.
    #[inline(always)]
    pub unsafe fn write_with(self, write: impl FnOnce(*mut D)) -> ValueWritten<'r, D> {
        write(self.0.as_mut_ptr());
        // SAFETY: the caller's contract: `write` wrote it whole.
        ValueWritten::at(unsafe { self.0.assume_init_mut() })
    }
}

/// A value written at its place ([`ValuePlace::write`]), owned by this one until the making it
/// is part of is whole ([`Self::keep`]): a making refused after it was written drops it where it
/// lies, so no place is left holding half of what was made.
///
/// Its place may be a part of a larger one its making writes whole through that one's own pointer
/// (a link's parameters in its kernel) while this one is an argument of the making. So it holds an
/// address and no reference: a reference an argument holds is the only way to its value until the
/// call returns, whether the call still uses it or not.
#[must_use = "dropped, it drops the value at its place: `keep` it, or hold it until the making is whole"]
pub struct ValueWritten<'r, D> {
    // Named, so no part of the value a holder reads through it is hidden behind one of its own.
    at: NonNull<D>,
    _lent: PhantomData<&'r mut D>,
}

impl<'r, D> ValueWritten<'r, D> {
    /// The owner of the value written at `value`.
    #[inline(always)]
    fn at(value: &'r mut D) -> Self {
        Self {
            at: NonNull::from(value),
            _lent: PhantomData,
        }
    }

    /// The making is whole: the value stays at its place, its owner's to drop.
    #[inline(always)]
    pub fn keep(self) {
        core::mem::forget(self);
    }

    /// Where the value lies.
    #[inline(always)]
    pub fn lies_at(&self) -> NonNull<D> {
        self.at
    }

    /// The value moved out of its place, which holds nothing after.
    // No method: this one derefs to its value, so a method here would be called in place of the
    // value's own of the same name (`Option::take`).
    #[inline(always)]
    pub fn into_value(written: Self) -> D {
        let this = core::mem::ManuallyDrop::new(written);
        // SAFETY: the value was written whole at its place and is owned by this one alone, which
        // is not dropped, so it is read out once.
        unsafe { this.at.as_ptr().read() }
    }

    /// The value moved to `to`, where it stays, in one copy that lies in no frame between: its
    /// place holds nothing after.
    ///
    /// # Safety
    /// `to` is valid for writes of a `D`, aligned for it and apart from the value's place.
    #[inline(always)]
    pub unsafe fn move_to(self, to: *mut D) {
        let this = core::mem::ManuallyDrop::new(self);
        // SAFETY: the value was written whole at its place and is owned by this one alone, which
        // is not dropped; the caller answers for `to`.
        unsafe { core::ptr::copy_nonoverlapping(this.at.as_ptr(), to, 1) }
    }

    /// The owner of the part of the value `part` addresses, for a value taken apart where it
    /// lies: each part then goes, or is dropped, by itself.
    ///
    /// # Safety
    /// `part` answers the address of a field of the value it is given, and reads nothing; no field
    /// is asked twice; and the whole is kept ([`Self::keep`]) once its parts are taken, neither
    /// read nor dropped.
    #[inline(always)]
    pub unsafe fn part<P>(&mut self, part: impl FnOnce(*mut D) -> *mut P) -> ValueWritten<'r, P> {
        ValueWritten {
            // SAFETY: a field of the value, whose place is not null.
            at: unsafe { NonNull::new_unchecked(part(self.at.as_ptr())) },
            _lent: PhantomData,
        }
    }
}

impl<D> Deref for ValueWritten<'_, D> {
    type Target = D;

    #[inline(always)]
    fn deref(&self) -> &D {
        // SAFETY: the value was written whole at its place (`ValuePlace::write`), lent for the
        // lifetime this one carries, and nothing else reaches it while this one is used.
        unsafe { self.at.as_ref() }
    }
}

impl<D> core::ops::DerefMut for ValueWritten<'_, D> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut D {
        // SAFETY: as `deref`, and `self` is borrowed for the change.
        unsafe { self.at.as_mut() }
    }
}

impl<D> Drop for ValueWritten<'_, D> {
    fn drop(&mut self) {
        // SAFETY: the value was written whole at its place (`ValuePlace::write`) and is owned by
        // this one alone, which nothing reads after this.
        unsafe { core::ptr::drop_in_place::<D>(self.at.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// Counts its drops in the cell it names.
    struct Counted<'a>(&'a Cell<usize>, u32);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// One block of an arena's memory, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block {
        _bytes: [u8; ARENA_ALIGN],
    }

    /// A value placed is read through its owner and every handle at one place, changed before it
    /// is shared, and dropped once, by its owner; a place past what is left is refused and its
    /// value dropped then. Turned red by an owner that does not drop its value, or drops it twice.
    #[test]
    fn a_placed_value_is_read_where_it_lies_and_dropped_once_by_its_owner() {
        let mut memory = [Block {
            _bytes: [0; ARENA_ALIGN],
        }; 2];
        let drops = Cell::new(0);
        let bytes = core::mem::size_of_val(&memory);
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes` bytes and outlive the
        // arena and the value placed in it, which nothing else uses.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), bytes) };
        let mut placed = arena.place(Counted(&drops, 1)).unwrap();
        placed.get_mut().1 = 2;
        // SAFETY: the handles are used only while `placed` lives, and nothing changes it then.
        let (one, two) = unsafe { (placed.share(), placed.share()) };
        assert_eq!((one.1, two.1, placed.1), (2, 2, 2));
        assert!(
            core::ptr::eq(&*one, &*placed),
            "the handle reads where the value lies"
        );
        let moved = placed;
        assert_eq!(one.1, 2, "moving the owner moves no byte of the value");
        drop(moved);
        assert_eq!(drops.get(), 1, "dropped once, by its owner");
        let refused = arena.place([0_u8; 64]);
        assert!(matches!(refused, Err(LendRefused::Exhausted { .. })));
    }

    /// A handle of a value that stands for the rest of the program reads it where it lies.
    /// Turned red by a handle that reads a copy.
    #[test]
    fn a_handle_of_a_static_value_reads_it_where_it_lies() {
        static VALUE: u32 = 7;
        let handle = PlacedRef::of_static(&VALUE);
        assert_eq!(*handle, 7);
        assert!(core::ptr::eq(&*handle, &VALUE));
    }

    /// A handle of a value its holder keeps in place reads it where it lies, every copy of the
    /// handle alike, and a write through a cell of it is the holder's. Turned red by a handle that
    /// reads a copy of the value it was made of.
    #[test]
    fn a_handle_of_a_value_held_in_place_reads_it_where_it_lies() {
        let held = Cell::new(1_u32);
        // SAFETY: `held` lies in this frame, unmoved, for every use of the handles below, and no
        // `&mut` of it is taken.
        let handle = unsafe { PlacedRef::of_place(NonNull::from(&held)) };
        let copy = handle;
        copy.set(2);
        assert_eq!((held.get(), handle.get()), (2, 2));
        assert!(
            core::ptr::eq(&*handle, &held),
            "the handle reads where the value lies"
        );
    }

    /// A value written at a place its owner does not lend is read there, through the owner and a
    /// handle, and dropped once, by the owner, the place left to its holder. Turned red by an owner
    /// that reads anywhere but the place it was given, or drops its value twice or not at all.
    #[test]
    fn a_value_written_at_a_held_place_is_read_there_and_dropped_once_by_its_owner() {
        let drops = Cell::new(0);
        let mut place = core::mem::MaybeUninit::<Counted<'_>>::uninit();
        let at = NonNull::from(&mut place).cast::<Counted<'_>>();
        // SAFETY: the place is a local's, aligned for the value and written whole by the closure;
        // the owner and its handle are its only way in, and the local outlives them.
        let mut owner = unsafe { Placed::written_at(at, |at| at.write(Counted(&drops, 1))) };
        owner.get_mut().1 = 3;
        // SAFETY: the handle is used only while `owner` lives, and nothing changes it then.
        let handle = unsafe { owner.share() };
        assert!(
            core::ptr::eq(&*handle, at.as_ptr()),
            "read where it was written"
        );
        assert_eq!((handle.1, owner.1), (3, 3));
        drop(owner);
        assert_eq!(drops.get(), 1, "dropped once, by its owner");
    }

    /// A vacant span is lent from the arena and holds nothing until it is filled: what is written
    /// in it then is read where the span lies and dropped once, by the owner the fill hands back,
    /// and a span past what is left is refused, taking nothing. Turned red by a vacant span that
    /// writes or drops a value before it is filled, or a fill that writes anywhere but the span.
    #[test]
    fn a_vacant_span_holds_nothing_until_it_is_filled() {
        let mut memory = [Block {
            _bytes: [0; ARENA_ALIGN],
        }; 2];
        let drops = Cell::new(0);
        let bytes = core::mem::size_of_val(&memory);
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes` bytes and outlive the
        // arena and the value placed in it, which nothing else uses.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), bytes) };
        let vacant = arena.vacant::<Counted<'_>>().unwrap();
        let at = vacant.at;
        assert_eq!(
            drops.get(),
            0,
            "nothing is written or dropped while the span is vacant"
        );
        // SAFETY: the closure writes a whole value.
        let placed = unsafe { vacant.fill(|at| at.write(Counted(&drops, 4))) };
        assert!(
            core::ptr::eq(&*placed, at.as_ptr()),
            "the value lies where the span was lent"
        );
        assert_eq!(placed.1, 4);
        drop(placed);
        assert_eq!(drops.get(), 1, "dropped once, by its owner");
        let refused = arena.vacant::<[u8; 64]>();
        assert!(matches!(refused, Err(LendRefused::Exhausted { .. })));
    }

    /// A laid arena's vacant span lies at the offset its plan gave it and holds nothing until it is
    /// filled, the span before it left as it was. Turned red by a span made anywhere but its
    /// offset.
    #[test]
    fn a_laid_vacant_span_lies_at_its_offset_and_holds_nothing_until_filled() {
        let mut memory = [Block {
            _bytes: [0; ARENA_ALIGN],
        }; 2];
        let drops = Cell::new(0);
        let bytes = core::mem::size_of_val(&memory);
        let base = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes` zero bytes and outlive the
        // arena and the value placed in it, which nothing else uses.
        let arena = unsafe { Arena::over_zeroed(base, bytes) };
        let second = At::laid(ARENA_ALIGN).expect("an offset on the alignment");
        // SAFETY: the one span asked lies inside the arena, apart from any other.
        let laid = unsafe { Laid::over(&arena, bytes) };
        let vacant = laid.vacant::<Counted<'_>>(second);
        assert_eq!(
            vacant.at.as_ptr().cast::<u8>(),
            base.as_ptr().wrapping_add(ARENA_ALIGN),
            "the span lies at its offset"
        );
        // SAFETY: the closure writes a whole value.
        let placed = unsafe { vacant.fill(|at| at.write(Counted(&drops, 4))) };
        assert_eq!((placed.1, drops.get()), (4, 0));
        drop(placed);
        assert_eq!(drops.get(), 1, "dropped once, by its owner");
        assert!(
            memory[0]._bytes.iter().all(|&b| b == 0),
            "the span before it is left as it was"
        );
    }

    /// Says a number, as the trait a handle is mapped to reads it.
    trait Numbered {
        fn number(&self) -> u32;
    }

    /// Two numbers, the second of which the trait says.
    struct Numbers {
        first: u32,
        second: u32,
    }

    impl Numbered for Numbers {
        fn number(&self) -> u32 {
            self.second
        }
    }

    fn as_numbered(value: &Numbers) -> &(dyn Numbered + 'static) {
        value
    }

    /// A handle mapped to a part of the value, or to the value as a trait it implements, reads the
    /// value where its owner holds it. Turned red by a map that reads a copy of the part, or
    /// answers a handle of anything but the part.
    #[test]
    fn a_mapped_handle_reads_the_part_where_the_owner_holds_it() {
        let mut memory = [Block {
            _bytes: [0; ARENA_ALIGN],
        }; 2];
        let bytes = core::mem::size_of_val(&memory);
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes` bytes and outlive the
        // arena and the value placed in it, which nothing else uses.
        let mut arena = unsafe { Arena::over(NonNull::from(&mut memory).cast::<u8>(), bytes) };
        let placed = arena
            .place(Numbers {
                first: 3,
                second: 9,
            })
            .unwrap();
        // SAFETY: the handles are used only while `placed` lives, and nothing changes it then.
        let handle = unsafe { placed.share() };
        let first = handle.map(|value| &value.first);
        let numbered: PlacedRef<dyn Numbered> = handle.map(as_numbered);
        assert_eq!((*first, numbered.number()), (3, 9));
        assert!(
            core::ptr::eq(&*first, &placed.first),
            "the part is read where the owner holds it"
        );
        assert!(
            core::ptr::eq(
                core::ptr::from_ref::<dyn Numbered>(&*numbered).cast::<u8>(),
                core::ptr::from_ref::<Numbers>(&*placed).cast::<u8>()
            ),
            "the value as a trait is the value where it lies"
        );
    }

    /// A value written at its place is dropped there, once, when the making is refused after it,
    /// so no place is left holding half of what was made; kept, it stays whole at the place, the
    /// owner's; a place never written holds nothing to drop. Turned red by `ValueWritten`'s drop
    /// left out (the refused making's value leaks at the place, which the next making overwrites),
    /// or run on a kept making (the owner's value dropped under it).
    #[test]
    fn a_value_written_at_its_place_goes_with_a_refused_making() {
        let dropped = Cell::new(0);
        let mut place = core::mem::MaybeUninit::uninit();
        {
            let _never_written = ValuePlace::new(&mut place);
        }
        assert_eq!(
            dropped.get(),
            0,
            "CONTROL: a place never written drops nothing"
        );
        let written = ValuePlace::new(&mut place).write(Counted(&dropped, 0));
        assert_eq!(
            dropped.get(),
            0,
            "CONTROL: written whole, nothing dropped yet"
        );
        drop(written);
        assert_eq!(
            dropped.get(),
            1,
            "a refused making drops the value where it lies"
        );
        ValuePlace::new(&mut place)
            .write(Counted(&dropped, 0))
            .keep();
        assert_eq!(dropped.get(), 1, "a whole making leaves it at the place");
        // SAFETY: the kept value is whole at the place, and this is its one drop.
        unsafe { place.assume_init_drop() };
        assert_eq!(dropped.get(), 2, "the owner's drop is the kept value's one");
    }

    /// A value written at its place part by part is owned there as one written whole is: read where
    /// it lies, and dropped once with a refused making. Turned red by a value written in parts that
    /// its owner does not drop, or one read from another place.
    #[test]
    fn a_value_written_in_parts_is_owned_at_its_place() {
        let dropped = Cell::new(0);
        let mut place = core::mem::MaybeUninit::uninit();
        let lies_at = place.as_ptr();
        // SAFETY: the closure writes both fields of the value at the pointer it is given.
        let written = unsafe {
            ValuePlace::new(&mut place).write_with(|at: *mut Counted<'_>| {
                core::ptr::addr_of_mut!((*at).0).write(&dropped);
                core::ptr::addr_of_mut!((*at).1).write(7);
            })
        };
        assert_eq!(written.1, 7);
        assert!(core::ptr::eq(written.lies_at().as_ptr(), lies_at));
        assert_eq!(dropped.get(), 0, "CONTROL: held");
        drop(written);
        assert_eq!(dropped.get(), 1);
    }

    /// A part written before the rest of its value is dropped alone by a refusal, and once with the
    /// whole after the rest is written round it. Turned red by a part no owner drops, or by one
    /// written elsewhere than in the value.
    #[test]
    fn a_part_written_first_is_its_owners_until_the_value_is_whole() {
        let dropped = Cell::new(0);
        let mut place = core::mem::MaybeUninit::<(Counted<'_>, u32)>::uninit();
        let mut whole = ValuePlace::new(&mut place);
        // SAFETY: the address of the value's first field.
        let part = unsafe { whole.part(|at| core::ptr::addr_of_mut!((*at).0)) };
        drop(part.write(Counted(&dropped, 1)));
        assert_eq!(dropped.get(), 1, "a refusal drops the part");
        // SAFETY: as above.
        let part = unsafe { whole.part(|at| core::ptr::addr_of_mut!((*at).0)) };
        part.write(Counted(&dropped, 2)).keep();
        // SAFETY: the first field is written above and the second here.
        let written = unsafe { whole.write_with(|at| core::ptr::addr_of_mut!((*at).1).write(3)) };
        assert_eq!((written.0 .1, written.1, dropped.get()), (2, 3, 1));
        drop(written);
        assert_eq!(dropped.get(), 2);
    }

    /// A value written in its place in a larger one is read through the larger one's own pointer
    /// inside the call that takes it as an argument, as a kernel is made around its parameters.
    /// Red only under Miri, by a `ValueWritten` that holds a reference: the call's argument is then
    /// the one way to the value until it returns.
    #[test]
    fn a_value_written_is_read_through_its_whole_by_the_call_that_takes_it() {
        fn made_around(whole: *mut (u32, u32), mut part: ValueWritten<'_, u32>) -> (u32, u32) {
            *part += 1;
            part.keep();
            // SAFETY: `whole` is the caller's value, its second part written, and the first is
            // written here before the whole is read.
            unsafe {
                core::ptr::addr_of_mut!((*whole).0).write(core::ptr::addr_of!((*whole).1).read());
                whole.read()
            }
        }
        let mut whole = core::mem::MaybeUninit::<(u32, u32)>::uninit();
        let at = whole.as_mut_ptr();
        // SAFETY: the second part's place, a local's, which holds nothing and outlives the call.
        let place =
            unsafe { &mut *core::ptr::addr_of_mut!((*at).1).cast::<core::mem::MaybeUninit<u32>>() };
        assert_eq!(made_around(at, ValuePlace::new(place).write(6)), (7, 7));
    }

    /// A method named on a value where it lies is the value's own: what is taken out of an option
    /// leaves its place written, and its owner may write it again. Turned red, as a build that does
    /// not compile, by a method of the owner's under the name.
    #[test]
    fn an_option_is_taken_from_and_written_again_where_it_lies() {
        let mut place = core::mem::MaybeUninit::uninit();
        let mut written = ValuePlace::new(&mut place).write(Some(6));
        let held = written.take();
        assert_eq!((held, *written), (Some(6), None));
        *written = held.map(|held| held + 1);
        assert_eq!(ValueWritten::into_value(written), Some(7));
    }

    /// A place made for one value holds a shorter one, where it lies. Turned red by a place of
    /// another address.
    #[test]
    fn a_place_holds_a_value_no_longer_than_the_one_it_was_made_for() {
        let mut place = core::mem::MaybeUninit::<[u64; 2]>::uninit();
        let at = place.as_ptr() as usize;
        let written = ValuePlace::new(place_within::<_, u32>(&mut place)).write(7);
        assert_eq!((*written, written.lies_at().as_ptr() as usize), (7, at));
    }

    /// A value written at its place leaves it once: taken, or moved to where it stays, it is
    /// dropped by its new owner alone, and taken apart, each part goes or is dropped by itself.
    /// Turned red by a taken or moved value dropped where it lay as well, or by a part whose owner
    /// drops another's.
    #[test]
    fn a_value_written_leaves_its_place_whole_or_part_by_part_and_is_dropped_once() {
        let (one, two) = (Cell::new(0), Cell::new(0));
        let mut place = core::mem::MaybeUninit::uninit();
        let taken = ValueWritten::into_value(ValuePlace::new(&mut place).write(Counted(&one, 3)));
        assert_eq!((taken.1, one.get()), (3, 0));
        drop(taken);
        assert_eq!(one.get(), 1, "by who took it");

        let mut stays = core::mem::MaybeUninit::<Counted<'_>>::uninit();
        let moved = ValuePlace::new(&mut place).write(Counted(&one, 4));
        // SAFETY: a place of this frame's, aligned for the value and apart from the first.
        unsafe { moved.move_to(stays.as_mut_ptr()) };
        assert_eq!(one.get(), 1, "the place it left drops nothing");
        // SAFETY: written whole above, and read out once.
        assert_eq!(unsafe { stays.assume_init_read() }.1, 4);
        assert_eq!(one.get(), 2, "where it stays");

        let mut pair = core::mem::MaybeUninit::uninit();
        let mut whole = ValuePlace::new(&mut pair).write((Counted(&one, 5), Counted(&two, 6)));
        // SAFETY: the pair's two fields, each asked once, and the pair is kept after.
        let (first, second) = unsafe {
            (
                whole.part(|at| core::ptr::addr_of_mut!((*at).0)),
                whole.part(|at| core::ptr::addr_of_mut!((*at).1)),
            )
        };
        whole.keep();
        assert_eq!((first.1, second.1), (5, 6));
        drop(second);
        assert_eq!((one.get(), two.get()), (2, 1), "the second part alone");
        drop(first);
        assert_eq!((one.get(), two.get()), (3, 1));
    }
}
