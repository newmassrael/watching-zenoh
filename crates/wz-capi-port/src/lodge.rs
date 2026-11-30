// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A value shared by counts as an `Arc` shares one, lying where its maker put it: in a box of its
//! own, or in a place a holder lent ([`Strong::lodge`]), so an ABI that keeps its objects in places
//! of its session's takes no memory for what its objects share.
//!
//! Two counts, as `Arc`'s: of the value, which is dropped with the last, and of the place, which
//! every count of the value holds once together and each weak count once more; the place is given
//! back with the last of them, by the function its maker named. A weak count reads the value only
//! by upgrading, which fails once the value is gone.
//!
//! Who keeps the two counts is the lodging's type ([`Counts`]): the lodging itself, two atomics
//! beside the value and no call ([`OwnCounts`], every lodging's unless its type names another), or
//! the functions its head names ([`ByFns`]), its lender's whose own count of the place it lent is
//! then the value's one count ([`Strong::lodge_counted_in`]), so a value lodged in a place its
//! holder already counts is not counted a second time.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{fence, AtomicBool, AtomicUsize, Ordering};

use alloc::boxed::Box;
use alloc::sync::Arc;

/// Where a value lies and its counts. Written once, when the value is lodged, and read through
/// the counts until the place is given back. Who keeps the counts is the type's `C` ([`Counts`]):
/// the lodging itself, two atomics beside the value ([`OwnCounts`], what every lodging but a
/// lender-counted one is), or the functions its head names ([`ByFns`]).
pub struct Lodging<T, C: Counts = OwnCounts> {
    counts: C,
    value: UnsafeCell<MaybeUninit<T>>,
}

/// How a lodged value and its place are counted: the textbook pair, a value's counts and its
/// place's keeps. The value is dropped with its last count, and its place goes back with the last
/// of its keeps and of the counts of the value together.
pub trait Counts {
    /// One more count of the value, made from one held.
    ///
    /// # Safety
    /// The caller holds a count of the value.
    unsafe fn hold(&self);
    /// One more count of the value while one is still held: `false`, counting nothing, once the
    /// value is gone or its counts are as many as a count can say.
    ///
    /// # Safety
    /// The caller holds a keep of the place.
    unsafe fn hold_if_standing(&self) -> bool;
    /// One count of the value let go of: `true` when it was the last, so the caller drops the
    /// value and then calls [`Self::value_gone`], and the place stands until it does.
    ///
    /// # Safety
    /// The caller lets go of a count it holds, once.
    unsafe fn let_go(&self) -> bool;
    /// The value was dropped after its last count: the place's keep every count held together is
    /// let go of, which gives the place back when no keep is left.
    ///
    /// # Safety
    /// Called once, after the value its last count let go of was dropped; nothing reads the
    /// lodging after.
    unsafe fn value_gone(&self);
    /// One more keep of the place, made from a count or a keep held.
    ///
    /// # Safety
    /// The caller holds a count or a keep.
    unsafe fn keep(&self);
    /// One keep of the place let go of; the last of them gives the place back.
    ///
    /// # Safety
    /// The caller lets go of a keep it holds, once; nothing reads the lodging after.
    unsafe fn let_go_keep(&self);

    /// How many counts of the value these counts hold, as far as they keep it; 0 for counts a
    /// lender keeps, whose count is the lender's to read.
    fn counted_now(&self) -> usize;
}

/// A lodging's own two counts and how its place goes back, inline in its head: two atomics, as
/// `Arc`'s, with no call to make.
pub struct OwnCounts {
    /// The counts of the value.
    strong: AtomicUsize,
    /// The counts of the place: each weak count, and one for every count of the value together.
    weak: AtomicUsize,
    /// What gives the place back, and what it is called with.
    give_back: unsafe fn(*mut c_void),
    context: *mut c_void,
}

impl OwnCounts {
    /// One count of the value and the keep every count holds together, the place given back by
    /// `give_back(context)`.
    fn first(give_back: unsafe fn(*mut c_void), context: *mut c_void) -> Self {
        Self {
            strong: AtomicUsize::new(1),
            weak: AtomicUsize::new(1),
            give_back,
            context,
        }
    }

    /// Counts no function reads: the head of a lodging its lender counts.
    fn unread() -> Self {
        Self {
            strong: AtomicUsize::new(0),
            weak: AtomicUsize::new(0),
            give_back: no_give_back,
            context: core::ptr::null_mut(),
        }
    }

    /// These counts as the counting functions are handed them.
    fn word(&self) -> *mut c_void {
        core::ptr::from_ref(self).cast_mut().cast::<c_void>()
    }
}

impl Counts for OwnCounts {
    #[inline]
    unsafe fn hold(&self) {
        // SAFETY: the caller's.
        unsafe { own_hold(self.word()) }
    }

    #[inline]
    unsafe fn hold_if_standing(&self) -> bool {
        // SAFETY: the caller's.
        unsafe { own_hold_if_standing(self.word()) }
    }

    #[inline]
    unsafe fn let_go(&self) -> bool {
        // SAFETY: the caller's.
        unsafe { own_let_go(self.word()) }
    }

    #[inline]
    unsafe fn value_gone(&self) {
        // SAFETY: the caller's.
        unsafe { own_release_place(self.word()) }
    }

    #[inline]
    unsafe fn keep(&self) {
        // SAFETY: the caller's.
        unsafe { own_keep(self.word()) }
    }

    #[inline]
    unsafe fn let_go_keep(&self) {
        // SAFETY: the caller's.
        unsafe { own_release_place(self.word()) }
    }

    fn counted_now(&self) -> usize {
        self.strong.load(Ordering::Acquire)
    }
}

/// Counts reached through the functions the lodging's head names ([`CountFns`]) with the word it
/// keeps: its lender's count of the place it lent, so a value lodged in a place its holder already
/// counts is not counted a second time ([`Strong::lodge_counted_in`]), or its own counts through
/// [`OWN_COUNTS`] ([`Strong::lodge_own_in`]), for a holder that lodges one form of value either way.
pub struct ByFns {
    /// The lodging's own counts, read by [`OWN_COUNTS`]; unread when its lender counts it.
    own: OwnCounts,
    fns: &'static CountFns,
    counted: *mut c_void,
}

impl Counts for ByFns {
    unsafe fn hold(&self) {
        // SAFETY: the caller's, and the head's functions are called with the word it names.
        unsafe { (self.fns.hold)(self.counted) }
    }

    unsafe fn hold_if_standing(&self) -> bool {
        // SAFETY: as `hold`.
        unsafe { (self.fns.hold_if_standing)(self.counted) }
    }

    unsafe fn let_go(&self) -> bool {
        // SAFETY: as `hold`.
        unsafe { (self.fns.let_go)(self.counted) }
    }

    unsafe fn value_gone(&self) {
        // SAFETY: as `hold`.
        unsafe { (self.fns.value_gone)(self.counted) }
    }

    unsafe fn keep(&self) {
        // SAFETY: as `hold`.
        unsafe { (self.fns.keep)(self.counted) }
    }

    unsafe fn let_go_keep(&self) {
        // SAFETY: as `hold`.
        unsafe { (self.fns.let_go_keep)(self.counted) }
    }

    fn counted_now(&self) -> usize {
        self.own.counted_now()
    }
}

/// How a lodged value and its place are counted, each function called with the word a [`ByFns`]
/// head keeps: [`Counts`]' functions, named in the head.
pub struct CountFns {
    /// [`Counts::hold`].
    pub hold: unsafe fn(*mut c_void),
    /// [`Counts::hold_if_standing`].
    pub hold_if_standing: unsafe fn(*mut c_void) -> bool,
    /// [`Counts::let_go`].
    pub let_go: unsafe fn(*mut c_void) -> bool,
    /// [`Counts::value_gone`].
    pub value_gone: unsafe fn(*mut c_void),
    /// [`Counts::keep`].
    pub keep: unsafe fn(*mut c_void),
    /// [`Counts::let_go_keep`].
    pub let_go_keep: unsafe fn(*mut c_void),
}

/// [`OwnCounts`] as counting functions, for a [`ByFns`] head that counts itself.
pub static OWN_COUNTS: CountFns = CountFns {
    hold: own_hold,
    hold_if_standing: own_hold_if_standing,
    let_go: own_let_go,
    value_gone: own_release_place,
    keep: own_keep,
    let_go_keep: own_release_place,
};

/// The own counts at `counted`.
///
/// # Safety
/// `counted` is a lodging's own counts, held by the caller's count or keep.
unsafe fn own_counts<'a>(counted: *mut c_void) -> &'a OwnCounts {
    // SAFETY: the caller's.
    unsafe { &*counted.cast::<OwnCounts>() }
}

unsafe fn own_hold(counted: *mut c_void) {
    // SAFETY: the caller holds a count. Relaxed, as `Arc`'s: a new count is made from one held.
    unsafe { own_counts(counted) }
        .strong
        .fetch_add(1, Ordering::Relaxed);
}

unsafe fn own_hold_if_standing(counted: *mut c_void) -> bool {
    // SAFETY: the caller holds a keep, so the counts stand.
    let strong = unsafe { &own_counts(counted).strong };
    let mut seen = strong.load(Ordering::Relaxed);
    loop {
        if seen == 0 {
            return false;
        }
        // A count past the most would wrap to none held, and the next let go of would drop the
        // value under the counts still held: refused, as a value gone is.
        let Some(next) = seen.checked_add(1) else {
            return false;
        };
        match strong.compare_exchange_weak(seen, next, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => return true,
            Err(now) => seen = now,
        }
    }
}

unsafe fn own_let_go(counted: *mut c_void) -> bool {
    // SAFETY: the caller's count holds the counts.
    if unsafe { own_counts(counted) }
        .strong
        .fetch_sub(1, Ordering::Release)
        != 1
    {
        return false;
    }
    fence(Ordering::Acquire);
    true
}

unsafe fn own_keep(counted: *mut c_void) {
    // SAFETY: the caller holds a count or a keep.
    unsafe { own_counts(counted) }
        .weak
        .fetch_add(1, Ordering::Relaxed);
}

/// Let go of one keep of the place; the last gives it back.
///
/// # Safety
/// The caller holds a keep of the place and lets go of it once, here.
unsafe fn own_release_place(counted: *mut c_void) {
    // SAFETY: the caller's keep holds the place.
    let own = unsafe { own_counts(counted) };
    if own.weak.fetch_sub(1, Ordering::Release) != 1 {
        return;
    }
    fence(Ordering::Acquire);
    let (give_back, context) = (own.give_back, own.context);
    // SAFETY: no keep is left, so nothing reads the place; its maker named how it goes back.
    unsafe { give_back(context) };
}

/// Nothing to give back: the place of a lodging its lender counts goes back by its lender.
unsafe fn no_give_back(_context: *mut c_void) {}

impl<T, C: Counts> Lodging<T, C> {
    /// A place for one value, holding none.
    pub const fn vacant() -> MaybeUninit<Self> {
        MaybeUninit::uninit()
    }
}

/// No place for a value: the heap refused its box, or every place of a table is held. What a
/// maker answers in place of ending the program, as a C ABI answers its failed `malloc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoPlace;

/// A place a holder lent for one lodged value, with what gives it back: what a session's region,
/// a table of slots or a static table ([`StaticPlaces`]) hands a maker, which lodges its value
/// there ([`Strong::lodge_at`]). Dropped unused, the place goes back at once.
pub struct Lent<T, C: Counts = OwnCounts> {
    place: NonNull<MaybeUninit<Lodging<T, C>>>,
    give_back: unsafe fn(*mut c_void),
    context: *mut c_void,
}

impl<T, C: Counts> Lent<T, C> {
    /// The layout of a place a `T` is lodged in: what a holder that lends places for values it
    /// does not name lays each of them out by ([`Self::of_bytes`]).
    pub const LAYOUT: Layout = Layout::new::<MaybeUninit<Lodging<T, C>>>();

    /// The place `bytes` names, for a `T`: [`NoPlace`], the place given back at once, when it
    /// is smaller or less aligned than a `T`'s lodging ([`Self::LAYOUT`]).
    #[inline]
    pub fn of_bytes(bytes: LentBytes) -> Result<Self, NoPlace> {
        // The check is one body for every `T`; what is a `T`'s is the cast alone.
        let bytes = bytes.fitting(Self::LAYOUT)?;
        // SAFETY: `LentBytes::new`'s, for a place at least as large and as aligned as a `T`'s
        // lodging (`LentBytes::fitting`).
        Ok(unsafe { Self::new(bytes.place.cast(), bytes.give_back, bytes.context) })
    }

    /// A place in a box of its own, given back to the heap with the last count of what is lodged
    /// there, or at once when dropped unused; [`NoPlace`] when the heap refuses the box. What a
    /// holder with no place of its own to lend hands a maker.
    pub fn try_boxed() -> Result<Self, NoPlace> {
        // Laid out as `Box::new(Lodging::vacant())` lays it out, so `free_box` gives it back.
        let layout = Self::LAYOUT;
        // SAFETY: a lodging has bytes: its counts.
        let place = NonNull::new(unsafe { alloc::alloc::alloc(layout) })
            .ok_or(NoPlace)?
            .cast::<MaybeUninit<Lodging<T, C>>>();
        // SAFETY: the block is this place's alone, of a lodging's layout from the global
        // allocator, valid for writes of one and holding none; `free_box` gives it back once,
        // with a value lodged there or none.
        Ok(unsafe { Self::new(place, free_box::<T, C>, place.as_ptr().cast::<c_void>()) })
    }

    /// The place at `place`, which `give_back(context)` gives back once.
    ///
    /// # Safety
    /// As [`Strong::lodge`]'s `place`, `give_back` and `context`; and `give_back(context)` may
    /// also run with no value lodged, when the lent place is dropped unused.
    pub unsafe fn new(
        place: NonNull<MaybeUninit<Lodging<T, C>>>,
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        Self {
            place,
            give_back,
            context,
        }
    }
}

impl<T, C: Counts> Drop for Lent<T, C> {
    fn drop(&mut self) {
        // SAFETY: `new`'s: nothing was lodged, so the place goes back now, once.
        unsafe { (self.give_back)(self.context) };
    }
}

/// A place of a layout a holder lent for a value of a type it does not name, with what gives it
/// back: what a session's memory, laid out by the layouts an ABI stated at its open, hands the ABI,
/// which lodges its value there as in any lent place ([`Lent::of_bytes`]). Dropped unused, the
/// place goes back at once.
pub struct LentBytes {
    place: NonNull<u8>,
    layout: Layout,
    give_back: unsafe fn(*mut c_void),
    context: *mut c_void,
}

impl LentBytes {
    /// The place of `layout` at `place`, which `give_back(context)` gives back once.
    ///
    /// # Safety
    /// As [`Lent::new`]'s, for a place valid for writes of `layout` and aligned to it.
    pub unsafe fn new(
        place: NonNull<u8>,
        layout: Layout,
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        Self {
            place,
            layout,
            give_back,
            context,
        }
    }

    /// The layout the place holds.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// These bytes, to be given back by what a lodging there names and no longer by their drop,
    /// when they hold at least `layout`; [`NoPlace`], the place given back at once, when they are
    /// smaller or less aligned.
    fn fitting(self, layout: Layout) -> Result<ManuallyDrop<Self>, NoPlace> {
        if self.layout.size() < layout.size() || self.layout.align() < layout.align() {
            return Err(NoPlace);
        }
        Ok(ManuallyDrop::new(self))
    }
}

impl Drop for LentBytes {
    fn drop(&mut self) {
        // SAFETY: `new`'s: nothing was lodged, so the place goes back now, once.
        unsafe { (self.give_back)(self.context) };
    }
}

/// Places for lodged values in a `static`, each lent to one value at a time and taken back with
/// the last count of it: a value the whole process shares lies in one of them, so it asks nothing
/// of a pool or a heap, and a table with every place held refuses the next value, never ending
/// the program. A `static` never moves, so a lock made in a place stays where it was made.
pub struct StaticPlaces<T, const N: usize> {
    places: [UnsafeCell<MaybeUninit<Lodging<T>>>; N],
    /// Whether each place is lent.
    held: [AtomicBool; N],
}

// SAFETY: a place is written only by the one lend that took its mark, and read after through the
// counts of the value lodged there, which are shared and sent as `Strong<T>` is.
unsafe impl<T: Send + Sync, const N: usize> Sync for StaticPlaces<T, N> {}

impl<T, const N: usize> StaticPlaces<T, N> {
    /// A table with no place lent.
    pub const fn new() -> Self {
        Self {
            places: [const { UnsafeCell::new(MaybeUninit::uninit()) }; N],
            held: [const { AtomicBool::new(false) }; N],
        }
    }

    /// A place no value holds, lent until the last count of what is lodged there lets it go;
    /// `None` when every place is held.
    pub fn lend(&'static self) -> Option<Lent<T>> {
        for (place, held) in self.places.iter().zip(&self.held) {
            // Acquire, to see the drop of the value the place held last before it is written again.
            if held
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                // SAFETY: the place is this table's, which never moves, and holds no value now that
                // its mark is this call's; `free_mark` clears the mark once, after the last count.
                return Some(unsafe {
                    Lent::new(
                        NonNull::new_unchecked(place.get()),
                        free_mark,
                        core::ptr::from_ref(held).cast_mut().cast::<c_void>(),
                    )
                });
            }
        }
        None
    }

    /// How many places are lent. For tests and diagnostics.
    pub fn lent(&self) -> usize {
        self.held
            .iter()
            .filter(|held| held.load(Ordering::Relaxed))
            .count()
    }
}

impl<T, const N: usize> Default for StaticPlaces<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Clear the mark of a static place: the place is free for the next value.
///
/// # Safety
/// `context` is the mark of a place [`StaticPlaces::lend`] lent, cleared once.
unsafe fn free_mark(context: *mut c_void) {
    // SAFETY: the caller's: the mark is a static table's, which outlives every call.
    unsafe { &*context.cast::<AtomicBool>() }.store(false, Ordering::Release);
}

/// A count of a lodged value; dropped, it lets go of it. `C` is who keeps the counts
/// ([`Counts`]): the lodging itself unless the type names another.
pub struct Strong<T, C: Counts = OwnCounts> {
    at: NonNull<Lodging<T, C>>,
}

/// A count of a lodged value's place, which reads the value only by upgrading ([`Self::upgrade`]).
pub struct WeakRef<T, C: Counts = OwnCounts> {
    at: NonNull<Lodging<T, C>>,
}

// SAFETY: as `Arc<T>`'s: the counts are atomic or the lender's, which a lender's `CountFns` may be
// called with from any thread, and the value is shared and sent with them.
unsafe impl<T: Send + Sync, C: Counts> Send for Strong<T, C> {}
// SAFETY: as `Send`.
unsafe impl<T: Send + Sync, C: Counts> Sync for Strong<T, C> {}
// SAFETY: as `Strong`'s.
unsafe impl<T: Send + Sync, C: Counts> Send for WeakRef<T, C> {}
// SAFETY: as `Send`.
unsafe impl<T: Send + Sync, C: Counts> Sync for WeakRef<T, C> {}

impl<T> Strong<T> {
    /// The value `make` writes in a box of its own ([`Lent::try_boxed`]), where it stays: what a
    /// value holding a lock is made in, its locks made there ([`crate::os::mutex_in`]). [`NoPlace`]
    /// when the heap refuses the box, with `make` not called.
    ///
    /// # Safety
    /// `make` leaves a valid `T` in the place it is handed, which is valid for writes of one,
    /// aligned for it and holds none.
    pub unsafe fn try_boxed_in(make: impl FnOnce(NonNull<T>)) -> Result<Self, NoPlace> {
        let lent = Lent::try_boxed()?;
        // SAFETY: the caller's.
        Ok(unsafe { Self::lodge_at(lent, make) })
    }

    /// `value` in the place `lent` names, given back with the last count of the value and of
    /// its place. Safe where [`Self::lodge_at`] is not: the whole value is written at once.
    pub fn new_at(lent: Lent<T>, value: T) -> Self {
        let write = |at: NonNull<T>| {
            // SAFETY: the place `lodge_at` hands is valid for writes of a `T` and holds none.
            unsafe { at.as_ptr().write(value) }
        };
        // SAFETY: `write` leaves `value` whole in the place it is handed.
        unsafe { Self::lodge_at(lent, write) }
    }

    /// The value `make` writes in the place `lent` names, where it stays: the place a session's
    /// region, a table of slots or a static table ([`StaticPlaces::lend`]) lent, given back with
    /// the last count of the value and of its place.
    ///
    /// # Safety
    /// `make` leaves a valid `T` in the place it is handed, which is valid for writes of one,
    /// aligned for it and holds none.
    pub unsafe fn lodge_at(lent: Lent<T>, make: impl FnOnce(NonNull<T>)) -> Self {
        let lent = core::mem::ManuallyDrop::new(lent);
        // SAFETY: `Lent::new`'s for the place, now the value's, given back by the counts and not
        // by the lent place's drop; `make` is the caller's.
        unsafe { Self::lodge_in(lent.place, make, lent.give_back, lent.context) }
    }

    /// `value` in the place at `place`, which `give_back(context)` gives back once, after the
    /// last count of the value and of its place is let go of.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Lodging<T>`, holds none, and stands until
    /// `give_back(context)` runs; `give_back` may be called from any thread that lets go of the
    /// last count.
    pub unsafe fn lodge(
        place: NonNull<MaybeUninit<Lodging<T>>>,
        value: T,
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        let write = |at: NonNull<T>| {
            // SAFETY: the place `lodge_in` hands is valid for writes of a `T` and holds none.
            unsafe { at.as_ptr().write(value) }
        };
        // SAFETY: the caller's, and `write` leaves `value` in the place it is handed.
        unsafe { Self::lodge_in(place, write, give_back, context) }
    }

    /// The value `make` writes in the place at `place`, where it stays, as [`Self::lodge`] lodges
    /// one: what a value holding a lock is made in, its locks made there
    /// ([`crate::os::mutex_in`]).
    ///
    /// # Safety
    /// As [`Self::lodge`]; and `make` leaves a valid `T` in the place it is handed, which is valid
    /// for writes of one, aligned for it and holds none.
    pub unsafe fn lodge_in(
        place: NonNull<MaybeUninit<Lodging<T>>>,
        make: impl FnOnce(NonNull<T>),
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        // SAFETY: the caller's.
        unsafe { Self::lodge_counts(place, OwnCounts::first(give_back, context), make) }
    }
}

impl<T> Strong<T, ByFns> {
    /// The value `make` writes in the place at `place`, where it stays, counted by its lender:
    /// `fns` with `counted` are the one count of the value and of the place it lies in, so the
    /// lender's count of the place is not a second count beside the lodging's. The first count of the
    /// value is taken here (`CountFns::hold`); the lender gives the place back after the value was
    /// dropped and the last keep let go of.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Lodging<T, ByFns>`, holds none, and stands until the lender
    /// has seen the value gone (`CountFns::value_gone`) and the last keep let go of; `counted`
    /// stands as long; `fns` may be called with `counted` from any thread; `make` leaves a valid
    /// `T` in the place it is handed, which is valid for writes of one, aligned for it and holds
    /// none.
    pub unsafe fn lodge_counted_in(
        place: NonNull<MaybeUninit<Lodging<T, ByFns>>>,
        make: impl FnOnce(NonNull<T>),
        fns: &'static CountFns,
        counted: *mut c_void,
    ) -> Self {
        let head = ByFns {
            own: OwnCounts::unread(),
            fns,
            counted,
        };
        // SAFETY: the caller's: the value's first count is the lender's, taken before it is lent.
        unsafe {
            (fns.hold)(counted);
            Self::lodge_counts(place, head, make)
        }
    }

    /// [`Strong::lodge_in`] for a holder that names its lodging `ByFns` whoever counts it: the
    /// lodging's own counts, reached through [`OWN_COUNTS`].
    ///
    /// # Safety
    /// As [`Strong::lodge_in`].
    pub unsafe fn lodge_own_in(
        place: NonNull<MaybeUninit<Lodging<T, ByFns>>>,
        make: impl FnOnce(NonNull<T>),
        give_back: unsafe fn(*mut c_void),
        context: *mut c_void,
    ) -> Self {
        let at = place.cast::<Lodging<T, ByFns>>().as_ptr();
        // SAFETY: the caller's: the head is written in the place, where it stays, so the word that
        // names its own counts is theirs for the lodging's life.
        unsafe {
            addr_of_mut!((*at).counts).write(ByFns {
                own: OwnCounts::first(give_back, context),
                fns: &OWN_COUNTS,
                counted: core::ptr::null_mut(),
            });
            let own = addr_of_mut!((*at).counts.own).cast::<c_void>();
            addr_of_mut!((*at).counts.counted).write(own);
            make(NonNull::new_unchecked(
                addr_of_mut!((*at).value).cast::<T>(),
            ));
        }
        Self { at: place.cast() }
    }

    /// [`Strong::try_boxed_in`] for a holder that names its lodging `ByFns`: a box of its own,
    /// counted by the lodging itself.
    ///
    /// # Safety
    /// As [`Strong::try_boxed_in`].
    pub unsafe fn try_boxed_own_in(make: impl FnOnce(NonNull<T>)) -> Result<Self, NoPlace> {
        let lent = core::mem::ManuallyDrop::new(Lent::<T, ByFns>::try_boxed()?);
        // SAFETY: `Lent::new`'s for the place, now the value's, given back by the counts and not
        // by the lent place's drop; `make` is the caller's.
        Ok(unsafe { Self::lodge_own_in(lent.place, make, lent.give_back, lent.context) })
    }
}

impl<T, C: Counts> Strong<T, C> {
    /// `counts`, the value's first count taken, and the value `make` writes, in the place.
    ///
    /// # Safety
    /// The place is valid for writes of a `Lodging<T, C>`, holds none and stands as `counts` say;
    /// `make` leaves a valid `T` in the place it is handed.
    unsafe fn lodge_counts(
        place: NonNull<MaybeUninit<Lodging<T, C>>>,
        counts: C,
        make: impl FnOnce(NonNull<T>),
    ) -> Self {
        let at = place.cast::<Lodging<T, C>>().as_ptr();
        // SAFETY: the caller's: each field is written once through a pointer to it, the value by
        // `make` in its cell (`UnsafeCell<MaybeUninit<T>>` has the layout of `T`), not null as it
        // is inside the place.
        unsafe {
            addr_of_mut!((*at).counts).write(counts);
            make(NonNull::new_unchecked(
                addr_of_mut!((*at).value).cast::<T>(),
            ));
        }
        Self { at: place.cast() }
    }

    fn lodging(&self) -> &Lodging<T, C> {
        // SAFETY: a count of the value holds its place.
        unsafe { self.at.as_ref() }
    }

    /// How many counts of the value are held, for a lodging that counts itself; 0 for one its
    /// lender counts ([`Strong::lodge_counted_in`]), whose count is the lender's to read.
    pub fn strong_count(this: &Self) -> usize {
        this.lodging().counts.counted_now()
    }

    /// A weak count of the place.
    pub fn downgrade(this: &Self) -> WeakRef<T, C> {
        // SAFETY: this count holds the place, so the lodging's counts stand.
        unsafe { this.lodging().counts.keep() };
        WeakRef { at: this.at }
    }

    /// Give this count up as a pointer, let go of later by [`Self::from_raw`].
    pub fn into_raw(this: Self) -> *mut c_void {
        let at = this.at;
        core::mem::forget(this);
        at.as_ptr().cast::<c_void>()
    }

    /// Where this count's value is lodged, as [`Self::into_raw`] names it, with no count given up:
    /// what [`Self::value_of`] reads while another count is held.
    pub fn as_raw(this: &Self) -> *const c_void {
        this.at.as_ptr().cast_const().cast::<c_void>()
    }

    /// The count [`Self::into_raw`] gave up.
    ///
    /// # Safety
    /// `raw` is a count given up by [`Self::into_raw`] for a `T` counted by `C`, taken back once.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        // SAFETY: the caller's: the pointer is a lodging's, never null.
        Self {
            at: unsafe { NonNull::new_unchecked(raw.cast::<Lodging<T, C>>()) },
        }
    }

    /// The value a count given up by [`Self::into_raw`] holds, the count left held.
    ///
    /// # Safety
    /// `raw` is such a count, not yet taken back, held for `'a`.
    pub unsafe fn value_of<'a>(raw: *const c_void) -> &'a T {
        // SAFETY: the caller's: the count holds the value.
        unsafe { (*(*raw.cast::<Lodging<T, C>>()).value.get()).assume_init_ref() }
    }
}

impl<T, C: Counts> Clone for Strong<T, C> {
    fn clone(&self) -> Self {
        // SAFETY: a new count is made from this one held, which keeps the value.
        unsafe { self.lodging().counts.hold() };
        Self { at: self.at }
    }
}

impl<T, C: Counts> core::ops::Deref for Strong<T, C> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: a count of the value keeps it.
        unsafe { (*self.lodging().value.get()).assume_init_ref() }
    }
}

impl<T, C: Counts> Drop for Strong<T, C> {
    fn drop(&mut self) {
        // SAFETY: this count is let go of once, here.
        if !unsafe { self.lodging().counts.let_go() } {
            return;
        }
        // SAFETY: the last count of the value drops it, once; the place stands on the keep every
        // count of the value held together, let go of after, and nothing reads it after that.
        unsafe {
            (*self.lodging().value.get()).assume_init_drop();
            self.lodging().counts.value_gone();
        }
    }
}

impl<T, C: Counts> WeakRef<T, C> {
    /// A count of the value, while one is still held and the counts have room for one more: none
    /// when the value is gone, or when its counts are as many as a count can say.
    pub fn upgrade(&self) -> Option<Strong<T, C>> {
        // SAFETY: a weak count holds the place, so its counts stand. The count is made only once
        // the counts took it: a `Strong` made and dropped on a refusal would let go of a count
        // never taken.
        unsafe { self.at.as_ref().counts.hold_if_standing() }.then(|| Strong { at: self.at })
    }

    /// Give this count up as a pointer, let go of later by [`Self::from_raw`].
    pub fn into_raw(this: Self) -> *mut c_void {
        let at = this.at;
        core::mem::forget(this);
        at.as_ptr().cast::<c_void>()
    }

    /// The count [`Self::into_raw`] gave up.
    ///
    /// # Safety
    /// `raw` is a count given up by [`Self::into_raw`] for a `T` counted by `C`, taken back once.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        // SAFETY: the caller's: the pointer is a lodging's, never null.
        Self {
            at: unsafe { NonNull::new_unchecked(raw.cast::<Lodging<T, C>>()) },
        }
    }
}

impl<T, C: Counts> Drop for WeakRef<T, C> {
    fn drop(&mut self) {
        // SAFETY: this keep holds the place and is let go of once, here; nothing reads the place
        // after it.
        unsafe { self.at.as_ref().counts.let_go_keep() };
    }
}

/// A count of a value its holder neither names nor reads, held for what the value keeps alive: a
/// value in a box of its own (`Arc`), or one lodged where its maker put it ([`Strong`]), so a
/// holder that keeps another's value takes no memory for it when the value is lodged. A copy is one
/// more count; a drop lets one go, and the last lets the value go as its own count says.
#[derive(Clone)]
pub struct Kept(KeptForm);

/// The count a [`Kept`] holds. Copying one is all it is read for: the copy is one more count of
/// the same value, and dropping a form lets its count go.
enum KeptForm {
    Shared(Arc<dyn Send + Sync>),
    Lodged(LodgedCount),
}

impl Clone for KeptForm {
    fn clone(&self) -> Self {
        match self {
            Self::Shared(held) => Self::Shared(Arc::clone(held)),
            Self::Lodged(count) => Self::Lodged(count.clone()),
        }
    }
}

/// A count of a lodged value whose type is named only by the two functions that take and let go
/// of a count of it.
struct LodgedCount {
    raw: NonNull<c_void>,
    retain: unsafe fn(*const c_void),
    release: unsafe fn(*mut c_void),
}

// SAFETY: made only from a `Strong<T>` with `T: Send + Sync` ([`Kept::lodged`]), which is both.
unsafe impl Send for LodgedCount {}
// SAFETY: as `Send`.
unsafe impl Sync for LodgedCount {}

impl Kept {
    /// One count of `value`, in a box of its own.
    pub fn shared(value: Arc<dyn Send + Sync>) -> Self {
        Self(KeptForm::Shared(value))
    }

    /// The count `count` is, of a value lodged where its maker put it.
    pub fn lodged<T: Send + Sync>(count: Strong<T>) -> Self {
        Self(KeptForm::Lodged(LodgedCount {
            // SAFETY: `into_raw` gives up a count of a lodging, which is never null.
            raw: unsafe { NonNull::new_unchecked(Strong::into_raw(count)) },
            retain: retain_raw::<T>,
            release: release_raw::<T>,
        }))
    }
}

impl core::fmt::Debug for Kept {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self.0 {
            KeptForm::Shared(_) => "Kept::Shared",
            KeptForm::Lodged(_) => "Kept::Lodged",
        })
    }
}

impl Clone for LodgedCount {
    fn clone(&self) -> Self {
        // SAFETY: this count holds the value, so another may be taken from it.
        unsafe { (self.retain)(self.raw.as_ptr().cast_const()) };
        Self {
            raw: self.raw,
            retain: self.retain,
            release: self.release,
        }
    }
}

impl Drop for LodgedCount {
    fn drop(&mut self) {
        // SAFETY: this count was given up by `Strong::into_raw` (or taken by `retain_raw`) and is
        // let go of once, here.
        unsafe { (self.release)(self.raw.as_ptr()) };
    }
}

/// Take one more count of the value lodged at `raw`.
///
/// # Safety
/// `raw` names a lodging of a `T` of which the caller holds a count.
pub(crate) unsafe fn retain_raw<T>(raw: *const c_void) {
    // SAFETY: the caller's count holds the lodging; one more is made from it, as `Strong::clone`'s.
    unsafe { (*raw.cast::<Lodging<T>>()).counts.hold() };
}

/// Let go of one count of the value lodged at `raw`.
///
/// # Safety
/// `raw` is a count of a `T`'s lodging that the caller gives up, once.
pub(crate) unsafe fn release_raw<T>(raw: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Strong::<T>::from_raw(raw) });
}

/// Give back a box [`Lent::try_boxed`] made.
///
/// # Safety
/// `context` is that box, whose value was dropped or never written, given back once.
unsafe fn free_box<T, C: Counts>(context: *mut c_void) {
    // SAFETY: the caller's; a vacant lodging drops nothing of the value.
    drop(unsafe { Box::from_raw(context.cast::<MaybeUninit<Lodging<T, C>>>()) });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value holding a lock, made in its lodging's place with its lock made there, is read and
    /// locked through every count, and the place goes back once, after the last. Turned red by a
    /// `lodge_in` that writes the counts or the value anywhere but the place it was handed.
    #[test]
    fn a_value_made_in_its_place_is_shared_by_its_counts() {
        struct Held {
            count: crate::os::Mutex<u32>,
        }
        let mut place = Lodging::<Held>::vacant();
        let given = AtomicUsize::new(0);
        let make = |at: NonNull<Held>| {
            // SAFETY: the place is the lodging's, valid for one `Held`, never moved while counted.
            unsafe {
                crate::os::mutex_in(
                    NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).count)),
                    |value| value.write(1),
                );
            }
        };
        // SAFETY: the place is vacant and stands, as the counter does, past every count here;
        // `make` makes the whole `Held`.
        let first = unsafe {
            Strong::lodge_in(
                NonNull::from(&mut place),
                make,
                count_back,
                core::ptr::from_ref(&given).cast_mut().cast::<c_void>(),
            )
        };
        let second = first.clone();
        *second.count.lock() += 1;
        assert_eq!(*first.count.lock(), 2);
        assert_eq!(Strong::strong_count(&first), 2);
        drop(first);
        assert_eq!(
            given.load(Ordering::Relaxed),
            0,
            "a count still holds the place"
        );
        drop(second);
        assert_eq!(given.load(Ordering::Relaxed), 1);
    }

    /// A static table lends each place to one value at a time: a full table refuses the next
    /// value, and a place goes back with the last count of its value, or at once when the place
    /// lent is dropped unused. Turned red by a lend that hands a held place again, or by a give
    /// back that leaves the place marked lent.
    #[test]
    fn a_static_table_lends_each_place_once_and_takes_it_back() {
        static TABLE: StaticPlaces<u32, 2> = StaticPlaces::new();
        let first_place = TABLE.lend().expect("CONTROL: a fresh table lends");
        let write = |at: NonNull<u32>| {
            // SAFETY: the place a lent place hands is valid for one `u32` and holds none.
            unsafe { at.as_ptr().write(1) }
        };
        // SAFETY: `write` makes the whole value.
        let first = unsafe { Strong::lodge_at(first_place, write) };
        let unused = TABLE.lend().expect("the second place is free");
        assert!(TABLE.lend().is_none(), "every place is held");
        drop(unused);
        assert_eq!(TABLE.lent(), 1, "a place dropped unused goes back at once");
        let copy = first.clone();
        drop(first);
        assert_eq!(*copy, 1);
        assert_eq!(TABLE.lent(), 1, "a count still holds the place");
        drop(copy);
        assert_eq!(TABLE.lent(), 0, "the last count gave the place back");
        assert!(TABLE.lend().is_some(), "a place given back is lent again");
    }

    /// A value made in a box of its own is read through its counts and dropped once, with the
    /// last of them. Turned red by a `try_boxed_in` that drops the value with the first count, or
    /// never.
    #[test]
    fn a_value_made_in_its_own_box_is_dropped_with_its_last_count() {
        struct Dropped<'a>(&'a AtomicUsize);
        impl Drop for Dropped<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let drops = AtomicUsize::new(0);
        let make = |at: NonNull<Dropped<'_>>| {
            // SAFETY: the place `try_boxed_in` hands is valid for one value and holds none.
            unsafe { at.as_ptr().write(Dropped(&drops)) }
        };
        // SAFETY: `make` makes the whole value.
        let first = unsafe { Strong::try_boxed_in(make) }.expect("the heap has room");
        let second = first.clone();
        drop(first);
        assert_eq!(drops.load(Ordering::Relaxed), 0, "a count still holds it");
        drop(second);
        assert_eq!(
            drops.load(Ordering::Relaxed),
            1,
            "dropped once, with the last"
        );
    }

    /// Count one giving back of a place, in the counter `context` names.
    ///
    /// # Safety
    /// `context` is an `AtomicUsize` that outlives the call.
    unsafe fn count_back(context: *mut c_void) {
        // SAFETY: the caller's.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::Relaxed);
    }

    /// A lodged value held by a key's keep is a count like any other: a copy of the keep is one
    /// more, a drop one less, and the place goes back once, after the last of them.
    ///
    /// # Control
    ///
    /// A keep whose copy takes no count gives the place back while a copy still holds it, which
    /// reds the second and third assertions.
    #[test]
    fn a_lodged_keep_counts_its_copies_and_the_place_goes_back_once() {
        let mut place = Lodging::<u32>::vacant();
        let given = AtomicUsize::new(0);
        // SAFETY: the place is vacant and stands, as the counter does, past every count here.
        let count = unsafe {
            Strong::lodge(
                NonNull::from(&mut place),
                7,
                count_back,
                core::ptr::from_ref(&given).cast_mut().cast::<c_void>(),
            )
        };
        let kept = Kept::lodged(count.clone());
        let copy = kept.clone();
        assert_eq!(
            Strong::strong_count(&count),
            3,
            "the keep and its copy are counts"
        );
        drop(kept);
        assert_eq!(
            Strong::strong_count(&count),
            2,
            "a dropped keep is one less"
        );
        drop(count);
        assert_eq!(
            given.load(Ordering::Relaxed),
            0,
            "the copy still holds the place"
        );
        drop(copy);
        assert_eq!(
            given.load(Ordering::Relaxed),
            1,
            "the last count gave the place back"
        );
    }

    /// A keep of a value in a box of its own is a count of the box: its copy is one more, and
    /// the box goes with the last of them.
    ///
    /// # Control
    ///
    /// A copy that makes a new box, or takes no count, leaves the box's count at two after the
    /// copy, which reds the first assertion.
    #[test]
    fn a_shared_keep_counts_its_copies() {
        let value: Arc<u32> = Arc::new(7);
        let kept = Kept::shared(value.clone());
        let copy = kept.clone();
        assert_eq!(
            Arc::strong_count(&value),
            3,
            "the keep and its copy are counts"
        );
        drop(kept);
        drop(copy);
        assert_eq!(Arc::strong_count(&value), 1, "both counts were let go of");
    }

    /// A weak count upgrades to a count while the value is held, and is refused, the counts left
    /// as they were, when the value has as many counts as a count can say.
    ///
    /// # Control
    ///
    /// The first upgrade, of a value with room for a count, is the control. An upgrade that adds
    /// to the count unchecked overflows it, which reds the refusal and the count after it.
    #[test]
    fn an_upgrade_past_the_most_counts_is_refused() {
        let count = Strong::new_at(Lent::try_boxed().expect("the test's heap"), 7u32);
        let weak = Strong::downgrade(&count);
        let upgraded = weak.upgrade().expect("CONTROL: the value is held");
        assert_eq!(Strong::strong_count(&count), 2, "the upgrade is a count");
        drop(upgraded);
        count
            .lodging()
            .counts
            .strong
            .store(usize::MAX, Ordering::Relaxed);
        assert!(weak.upgrade().is_none(), "no room for one more count");
        assert_eq!(
            Strong::strong_count(&count),
            usize::MAX,
            "a refused upgrade leaves the counts as they were"
        );
        // Back to the one count held, so the drops below give the box back as it was made.
        count.lodging().counts.strong.store(1, Ordering::Relaxed);
        drop(weak);
        drop(count);
    }

    /// A value counted by its lender (`Strong::lodge_counted_in`): the lender's counts are the one
    /// count. The value is dropped once, with its last count; an upgrade after that refuses; a keep
    /// that outlives every count gives the place back once, as it lets go. Turned red by a lodging
    /// that counts itself beside its lender, drops the value at a count that is not the last, or
    /// gives the place back while a keep stands.
    #[test]
    fn a_value_its_lender_counts_goes_with_the_last_count_and_its_place_with_the_last_keep() {
        struct Dropped<'a>(&'a AtomicUsize);
        impl Drop for Dropped<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let (dropped, given) = (AtomicUsize::new(0), AtomicUsize::new(0));
        // The lender's counts: no count of the value yet, and the one keep every count holds.
        let lender = OwnCounts {
            strong: AtomicUsize::new(0),
            weak: AtomicUsize::new(1),
            give_back: count_given,
            context: core::ptr::from_ref(&given).cast_mut().cast::<c_void>(),
        };
        // Read through its atomics alone, from the shared borrow the counting functions are handed.
        let counted = core::ptr::from_ref(&lender).cast_mut().cast::<c_void>();
        let mut place = Lodging::<Dropped<'_>, ByFns>::vacant();
        // SAFETY: the place and the lender are this frame's and outlive every count and keep; the
        // value is written whole.
        let first = unsafe {
            Strong::lodge_counted_in(
                NonNull::from(&mut place),
                |at| at.as_ptr().write(Dropped(&dropped)),
                &OWN_COUNTS,
                counted,
            )
        };
        assert_eq!(
            lender.strong.load(Ordering::SeqCst),
            1,
            "the first count is the lender's"
        );
        let second = first.clone();
        let keep = Strong::downgrade(&first);
        drop(first);
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "a count stands");
        drop(second);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "dropped once, with the last count"
        );
        assert!(
            keep.upgrade().is_none(),
            "an upgrade after the value went refuses"
        );
        assert_eq!(given.load(Ordering::SeqCst), 0, "the keep holds the place");
        drop(keep);
        assert_eq!(
            given.load(Ordering::SeqCst),
            1,
            "given back once, with the last keep"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }

    /// Count a place given back on the counter at `context`.
    ///
    /// # Safety
    /// `context` is a counter that outlives every place it counts.
    unsafe fn count_given(context: *mut c_void) {
        // SAFETY: the caller's.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::Relaxed);
    }

    /// A place lent by its bytes holds a value whose lodging fits it, and goes back once, with the
    /// value's last count; one too small for the value's lodging is refused and goes back at once.
    /// Turned red by an `of_bytes` that takes a place smaller than the lodging, or that gives a
    /// place back twice or not at all.
    #[test]
    fn a_place_lent_by_its_bytes_holds_the_lodgings_it_fits() {
        let given = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&given).cast_mut().cast::<c_void>();
        let mut small = Lodging::<u64>::vacant();
        // SAFETY: the place is the test's, valid for a `u64`'s lodging and holding none, and the
        // counter outlives it.
        let bytes = unsafe {
            LentBytes::new(
                NonNull::from(&mut small).cast(),
                Lent::<u64>::LAYOUT,
                count_given,
                context,
            )
        };
        assert_eq!(bytes.layout(), Lent::<u64>::LAYOUT);
        assert!(
            Lent::<[u64; 8]>::of_bytes(bytes).is_err(),
            "a lodging past the place is refused"
        );
        assert_eq!(
            given.load(Ordering::Relaxed),
            1,
            "the refused place went back"
        );
        let mut place = Lodging::<u64>::vacant();
        // SAFETY: as above.
        let bytes = unsafe {
            LentBytes::new(
                NonNull::from(&mut place).cast(),
                Lent::<u64>::LAYOUT,
                count_given,
                context,
            )
        };
        let lent = Lent::<u32>::of_bytes(bytes).expect("a smaller lodging fits the place");
        let count = Strong::new_at(lent, 7u32);
        assert_eq!(*count, 7);
        assert_eq!(
            given.load(Ordering::Relaxed),
            1,
            "the value holds the place"
        );
        drop(count);
        assert_eq!(
            given.load(Ordering::Relaxed),
            2,
            "the last count gave the place back"
        );
    }
}
