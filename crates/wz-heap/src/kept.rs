// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A value kept by a count of its holders (`Shared`), in memory of the heap or in a span of
//! memory that is itself kept by a count ([`Kept`]): a session's arena, which the runtime's state
//! and its task table are placed in. The last holder drops the value; a value placed in counted
//! memory then gives back its count of that memory, and the last count of the memory gives the
//! memory back. A waker or a join handle kept past the runtime is such a holder, so what it points
//! at stands until it lets go, wherever the memory came from.

use core::alloc::Layout;
use core::borrow::Borrow;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ptr::{self, NonNull};
use core::task::{RawWaker, RawWakerVTable, Waker};

use wz_own::{CountLayout, Owed, RetiresFirst, ONE_THREAD_LETS_GO};

/// A count of the holders of something, and what the last of them does when it lets go: the
/// ownership kernel's (`wz_own::DynCount`), taken and given back only by the holders below.
pub use wz_own::DynCount as Kept;

/// The heap's box ([`try_box`]), under the name a holder's box goes by.
pub use crate::Block;

/// `value` in a block of the heap's one body ([`crate::take_block`]), or `value` handed back when no block is
/// given: a box whose making a full heap does not end the program, and whose block goes back to
/// the body that lent it, the heap's or its pool's.
pub fn try_box<T>(value: T) -> Result<Block<T>, T> {
    Block::try_new(value)
}

/// One count of something kept ([`Kept`]), given back when this is dropped; the last gives what it
/// keeps back: what a value that lies in counted memory, or names a place in it, holds for as long
/// as it does.
#[derive(Clone)]
pub struct KeptHold(Owed<Kept>);

impl KeptHold {
    /// The hold of a count of `kept`, the caller's, which this gives back.
    ///
    /// # Safety
    /// `kept` is live and one count of it is the caller's to hand on, and what its last holder runs
    /// may be run on any thread.
    pub const unsafe fn of(kept: NonNull<Kept>) -> Self {
        // SAFETY: the caller's.
        Self(unsafe { Owed::from_raw(kept) })
    }

    /// A hold of another count of `kept`, taken while a count of it is held elsewhere: what a place
    /// that names the count by its pointer, and holds none itself, hands a new holder.
    ///
    /// # Safety
    /// A count of `kept` is held for the length of this call, and what its last holder runs may be
    /// run on any thread.
    pub unsafe fn another_of(kept: NonNull<Kept>) -> Self {
        // SAFETY: the caller's.
        Self(unsafe { Owed::another_of(kept) })
    }

    /// The count, for a value that takes one of its own.
    pub const fn kept(&self) -> NonNull<Kept> {
        self.0.at()
    }

    /// The count, its hold handed over with it to a holder that keeps only the pointer, which
    /// gives it back by [`Self::of`].
    pub fn into_raw(self) -> NonNull<Kept> {
        self.0.into_raw()
    }
}

/// The count of a held value's holders and the memory it is placed in: what every held value
/// starts with whatever its type, so what is done to it is one body for every type.
///
/// The drop of the value is not a word of the head: its count is a [`Kept`] that holders which
/// keep only a pointer give back by itself, so its last run (`Kept::last`) is one small body for
/// each held type, and a word more here would be a word more in every value an arena places.
#[repr(C)]
struct Head {
    kept: Kept,
    /// The memory the value is placed in, a count of which it holds: `None` on the heap.
    memory: Option<KeptHold>,
}

/// A value after its head, the count first, so a pointer to the count is a pointer to the whole.
#[repr(C)]
struct Held<T> {
    head: Head,
    value: T,
}

/// Write the head of a value placed at `at` in memory `memory` keeps, a count of which it takes,
/// its last holder running `last`.
///
/// # Safety
/// `at` is aligned and valid for a write of a `Head`.
#[inline(never)]
unsafe fn place_head(at: NonNull<Head>, memory: &KeptHold, last: unsafe fn(NonNull<Kept>)) {
    let head = Head {
        kept: Kept::new(last),
        memory: Some(memory.clone()),
    };
    // SAFETY: the caller's: the place is free for a head.
    unsafe { at.as_ptr().write(head) };
}

/// Memory of the heap for a held value of `layout`, its head written, its last holder running
/// `last`: `None` when the heap refuses it.
#[inline(never)]
fn box_head(layout: Layout, last: unsafe fn(NonNull<Kept>)) -> Option<NonNull<Head>> {
    // A held value starts with its head, so its layout is never of no bytes.
    if layout.size() == 0 {
        return None;
    }
    let at = crate::take_block(layout, false)?.cast::<Head>();
    // SAFETY: the memory was taken for the layout, which starts with a head and is at least
    // as aligned.
    unsafe {
        at.as_ptr().write(Head {
            kept: Kept::new(last),
            memory: None,
        })
    };
    Some(at)
}

/// The drop of a held value's type, handed the place the value lies at: `drop_in_place` of that
/// type itself, so the last holder of each type calls the type's own drop rather than carry a copy
/// of it in a body of its own.
type DropValue = unsafe fn(*mut u8);

/// The last holder of a placed value let go: the value `value_at` bytes past its count is dropped
/// where it lies by `drop_value`, and the count of the memory it held is given back. One body for
/// every held type.
///
/// # Safety
/// `kept` is the count of a held value [`Shared::placed`] or [`SharedClaim::placed`] wrote,
/// which no holder is left of; its value lies `value_at` bytes in and `drop_value` is its type's.
#[inline(never)]
unsafe fn end_placed(kept: NonNull<Kept>, value_at: usize, drop_value: DropValue) {
    let head = kept.cast::<Head>().as_ptr();
    // SAFETY: the caller's: the head is the value's, whose count of the memory is taken out of it
    // once, here, before the value goes, as the memory may go with it.
    let memory = unsafe { ptr::addr_of!((*head).memory).read() };
    // SAFETY: the caller's: the value lies `value_at` bytes in, inside its `Held`.
    let value = unsafe { head.cast::<u8>().add(value_at) };
    // SAFETY: the caller's: the value is live and dropped once, here.
    unsafe { drop_value(value) };
    drop(memory);
}

/// The last holder of a value of the heap let go: the value `value_at` bytes past its count is
/// dropped by `drop_value`, and its memory, boxed for `layout`, given back. One body for every
/// held type.
///
/// # Safety
/// `kept` is the count of a held value [`box_head`] allocated for `layout`, which no holder is
/// left of; its value lies `value_at` bytes in and `drop_value` is its type's.
#[inline(never)]
unsafe fn end_boxed(kept: NonNull<Kept>, value_at: usize, drop_value: DropValue, layout: Layout) {
    // SAFETY: the caller's: the value is live and dropped once, here, and then its memory is given
    // back once.
    unsafe {
        drop_value(kept.as_ptr().cast::<u8>().add(value_at));
        free_boxed(kept.cast(), layout);
    }
}

/// Give back the memory of the heap a held value of `layout` was boxed in, its value dropped.
///
/// # Safety
/// `at` is what [`box_head`] answered for `layout`, given back once.
#[inline(never)]
unsafe fn free_boxed(at: NonNull<Head>, layout: Layout) {
    // SAFETY: the caller's: `box_head` took the block for this layout.
    unsafe { crate::give_block(at.cast(), layout) };
}

/// Where the count of a held `T` lies: in its head, `Shared::<T>::VALUE_AT` bytes before the
/// value a holder points at.
struct HeldAt<T>(PhantomData<T>);

// SAFETY: every value a holder of this layout is made for lies in a `Held<T>` (`Shared::try_boxed`,
// `Shared::placed`, `SharedClaim::written`), whose head starts with its count (`repr(C)`) and
// stands until the value's last holder lets go, whose last run drops the value.
unsafe impl<T> CountLayout for HeldAt<T> {
    type Target = T;

    fn count(value: NonNull<T>) -> NonNull<Kept> {
        // SAFETY: as the implementation's: the value lies in a `Held<T>`.
        unsafe { Shared::<T>::held_of(value) }.cast()
    }
}

/// A value shared by a count of its holders: one of them. Cloning takes a count, dropping gives it
/// back, and the last drops the value and gives its memory back ([`Self::try_boxed`],
/// [`Self::placed`]). Where the value lies, its count `Self::VALUE_AT` bytes before it: a holder
/// reads its value with no arithmetic, and only a clone and a drop reach the count. Sent and shared
/// as an `Arc<T>` is (`wz_own::Owed`).
pub struct Shared<T>(Owed<HeldAt<T>>);

impl<T> Shared<T> {
    /// How many bytes past its count a held value lies.
    const VALUE_AT: usize = core::mem::offset_of!(Held<T>, value);

    /// The drop of a `T`, as the ends are handed it.
    // SAFETY: `T` is `Sized`, so `*mut T` and `*mut u8` are pointers with no metadata, which the
    // Rust reference's rules of function pointer ABI compatibility pass alike: a call through the
    // `unsafe fn(*mut u8)` is a call of `drop_in_place::<T>` with the same address. The ends hand
    // it the place of a `T` only.
    const DROP: DropValue =
        unsafe { core::mem::transmute::<unsafe fn(*mut T), DropValue>(ptr::drop_in_place::<T>) };

    /// `value` in memory of the heap, freed with it, or `value` handed back when the heap
    /// refuses its memory.
    pub fn try_boxed(value: T) -> Result<Self, T> {
        let Some(place) = Self::boxed_place() else {
            return Err(value);
        };
        // SAFETY: the value's place is written once, here.
        unsafe { place.as_ptr().write(value) };
        // SAFETY: the place `boxed_place` answered, written just above.
        Ok(unsafe { Self::boxed_at(place) })
    }

    /// The value `write` leaves in memory of the heap, freed with it, where it stays: how one too
    /// long for the frame of its maker is made. `None`, `write` not run, when the heap refuses its
    /// memory; a `write` that panics leaves the memory taken.
    ///
    /// # Safety
    /// `write` leaves a whole `T` in the place it is handed.
    pub unsafe fn try_boxed_with(write: impl FnOnce(&mut MaybeUninit<T>)) -> Option<Self> {
        let place = Self::boxed_place()?;
        // SAFETY: the value's place, aligned, reached by nothing else, and promising no value.
        write(unsafe { &mut *place.as_ptr().cast::<MaybeUninit<T>>() });
        // SAFETY: the place `boxed_place` answered, written whole by the caller's contract.
        Some(unsafe { Self::boxed_at(place) })
    }

    /// The place of a value in memory of the heap taken for it, its head written; `None` when the
    /// heap refuses it.
    fn boxed_place() -> Option<NonNull<T>> {
        let at = box_head(Self::layout(), Self::last_boxed)?.cast::<Held<T>>();
        // SAFETY: the memory holds a `Held<T>` whose head was written; the place of its value lies
        // inside it, which is not null.
        Some(unsafe { NonNull::new_unchecked(ptr::addr_of_mut!((*at.as_ptr()).value)) })
    }

    /// The first holder of the value at `place`.
    ///
    /// # Safety
    /// `place` is what [`Self::boxed_place`] answered, a whole `T` written there since, and is
    /// handed here once.
    unsafe fn boxed_at(place: NonNull<T>) -> Self {
        // SAFETY: the head's count of one holder, written by `box_head`, is handed over once; the
        // value's last holder may run on any thread, which `Owed` allows only where `T` is sent.
        Self(unsafe { Owed::from_raw(place) })
    }

    /// The bytes and alignment [`Self::placed`] writes.
    pub const fn layout() -> Layout {
        Layout::new::<Held<T>>()
    }

    /// `value` written at `at`, in memory `memory` keeps, a count of which it takes until its
    /// last holder lets go.
    ///
    /// # Safety
    /// `at` is aligned and valid for a write of [`Self::layout`], and nothing else uses those
    /// bytes while a count of `memory` is held; its memory holds `at`.
    pub unsafe fn placed(at: NonNull<u8>, value: T, memory: &KeptHold) -> Self {
        // SAFETY: the caller's: the place is aligned and free for a `Held<T>`, whose head lies at
        // its start.
        let claim = unsafe { SharedClaim::<T>::placed(at, memory) };
        // SAFETY: the claim's place holds no value yet, and is written whole once, here.
        unsafe { claim.value().as_ptr().write(value) };
        // SAFETY: written whole just above.
        unsafe { claim.written() }
    }

    /// Count the holder promised of this value ([`SharedClaim::promise`]) from here on, in place of
    /// this one, which goes: the value is written.
    ///
    /// # Safety
    /// `this` is what [`SharedClaim::written`] answered of the claim the promise was made of, and is
    /// handed here once, with no other holder taken of it.
    pub unsafe fn keep_promise(this: Self) {
        let value = this.0.into_raw();
        // SAFETY: the caller's: the count was held back by the promise and begins once, here.
        unsafe { HeldAt::<T>::count(value).as_ref().begin() };
    }

    /// The count this value is held by: what a holder that keeps only a pointer to it takes a
    /// count of ([`KeptHold::another_of`]) and gives one back by ([`KeptHold::of`]).
    pub fn kept(this: &Self) -> NonNull<Kept> {
        HeldAt::<T>::count(this.0.at())
    }

    /// The value, where it lies: what a holder that keeps no count names it by, and what
    /// [`Self::retain_live`] is handed back.
    pub fn as_ptr(this: &Self) -> NonNull<T> {
        this.0.at()
    }

    /// The value's place, this holder's count handed over with it to a holder that keeps only the
    /// pointer (a waker's word): [`Self::from_raw`] takes it back, once.
    pub fn into_raw(this: Self) -> NonNull<T> {
        this.0.into_raw()
    }

    /// The holder whose count [`Self::into_raw`] handed out with `value`.
    ///
    /// # Safety
    /// `value` and one count of it are what `Self::into_raw` answered of a holder of this type,
    /// taken back here once.
    pub unsafe fn from_raw(value: NonNull<T>) -> Self {
        // SAFETY: the caller's: the count is handed over once; the value's last holder may run on
        // any thread, which `Owed` allows only where `T` is sent.
        Self(unsafe { Owed::from_raw(value) })
    }

    /// Another holder of the value at `value`, taken while a holder that keeps only its pointer
    /// holds a count of it.
    ///
    /// # Safety
    /// `value` is what [`Self::into_raw`] answered of a holder of this type, and a count of it is
    /// held for the length of this call.
    pub unsafe fn another_of(value: NonNull<T>) -> Self {
        // SAFETY: the caller's.
        Self(unsafe { Owed::another_of(value) })
    }

    /// Whether the two hold the same value.
    pub fn ptr_eq(this: &Self, other: &Self) -> bool {
        this.0.at() == other.0.at()
    }

    /// How many holders the value has now, `this` among them.
    pub fn holders(this: &Self) -> usize {
        this.0.holders()
    }

    /// The count of the value at `value`, which lies in a `Held<T>` after it.
    ///
    /// # Safety
    /// `value` is what [`Self::as_ptr`] answered of a holder of this type.
    unsafe fn held_of(value: NonNull<T>) -> NonNull<Held<T>> {
        let at = value.as_ptr().cast::<u8>().wrapping_sub(Self::VALUE_AT);
        // SAFETY: the caller's: the value lies at that offset of its `Held<T>`, which is not null.
        unsafe { NonNull::new_unchecked(at.cast::<Held<T>>()) }
    }

    /// A holder of the value at `value`, taken while one of its holders is left; `None` once
    /// its last holder let go, though its place still stands.
    ///
    /// # Safety
    /// `value` is what [`Self::as_ptr`] answered of a holder of this type, and the place of its
    /// `Held<T>` stands: the memory it lies in was not given back.
    pub unsafe fn retain_live(value: NonNull<T>) -> Option<Self> {
        // SAFETY: the caller's: the value lies in a `Held<T>` whose place stands; the value's
        // last holder may run on any thread, which `Owed` allows only where `T` is sent.
        unsafe { Owed::retain_live(value) }.map(Self)
    }

    /// The last holder of a value of the heap let go: the value and its memory go.
    ///
    /// # Safety
    /// `kept` is the count of a `Held<T>` [`Self::try_boxed`] made, which no holder is left of.
    unsafe fn last_boxed(kept: NonNull<Kept>) {
        // SAFETY: the caller's: the value lies `VALUE_AT` bytes in, a `T`, in memory `box_head`
        // allocated for `Self::layout`.
        unsafe { end_boxed(kept, Self::VALUE_AT, Self::DROP, Self::layout()) }
    }

    /// The last holder of a placed value let go: the value is dropped where it lies, and the count
    /// of the memory it held is given back.
    ///
    /// # Safety
    /// `kept` is the count of a `Held<T>` [`Self::placed`] wrote, which no holder is left of.
    unsafe fn last_placed(kept: NonNull<Kept>) {
        // SAFETY: the caller's: the value lies `VALUE_AT` bytes in, a `T`.
        unsafe { end_placed(kept, Self::VALUE_AT, Self::DROP) }
    }
}

impl<T: RetiresFirst> Shared<T> {
    /// `value` written at `at` as [`Self::placed`] writes it, its last holder retiring the
    /// value's children ([`RetiresFirst`]) before the value is dropped.
    ///
    /// # Safety
    /// As [`Self::placed`]'s.
    pub unsafe fn placed_retiring_first(at: NonNull<u8>, value: T, memory: &KeptHold) -> Self {
        // SAFETY: the caller's, as `Self::placed`'s.
        let claim = unsafe { SharedClaim::<T>::placed_retiring_first(at, memory) };
        // SAFETY: the claim's place holds no value yet, and is written whole once, here.
        unsafe { claim.value().as_ptr().write(value) };
        // SAFETY: written whole just above.
        unsafe { claim.written() }
    }

    /// The last holder of a placed value that retires its children first let go: at no holder
    /// left, so no reach takes one, the value retires every child that reads it through
    /// `wz_own::Under` while it stands whole and only shared, and is dropped after, where it lies.
    ///
    /// # Safety
    /// `kept` is the count of a `Held<T>` [`SharedClaim::placed_retiring_first`] wrote, which no
    /// holder is left of.
    unsafe fn last_placed_retiring(kept: NonNull<Kept>) {
        // SAFETY: the caller's: the value lies `VALUE_AT` bytes in, inside its `Held<T>`.
        let value = unsafe { kept.cast::<u8>().add(Self::VALUE_AT) }.cast::<T>();
        // SAFETY: the value is whole; with no holder left nothing reaches it but its children's
        // `Under`s, which read it shared too, so no unique reference to it stands while they read.
        let parent = unsafe { value.as_ref() };
        parent.retire_children();
        if parent.stands_on() {
            return;
        }
        // SAFETY: the caller's, as `Self::last_placed`'s; no child is left to read the value.
        unsafe { end_placed(kept, Self::VALUE_AT, Self::DROP) }
    }

    /// End the value at `value`, which stood on past its last holder ([`RetiresFirst::stands_on`]):
    /// it is dropped where it lies and the count of the memory it held is given back, as its last
    /// holder would have.
    ///
    /// # Safety
    /// `value` is what [`Self::as_ptr`] answered of a holder of a value
    /// [`SharedClaim::placed_retiring_first`] wrote, whose last holder let go and left it standing;
    /// nothing reads it any more, and it is ended once.
    pub unsafe fn end_stood(value: NonNull<T>) {
        // SAFETY: the caller's: the value lies in a `Held<T>` which no holder is left of.
        unsafe { end_placed(Self::held_of(value).cast(), Self::VALUE_AT, Self::DROP) }
    }
}

// A holder's clone and drop are its count's (`Owed`): out of line, one small body per held type.
impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: core::fmt::Debug> core::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        (**self).fmt(f)
    }
}

impl<T> Borrow<T> for Shared<T> {
    fn borrow(&self) -> &T {
        self
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this holder keeps the value alive.
        unsafe { self.0.at().as_ref() }
    }
}

/// What a waker made of a holder of a value does ([`Shared::into_waker`]).
pub trait HeldWake: Send + Sync {
    /// The waker was woken, from any thread.
    fn wake_held(&self);
}

impl<T: HeldWake> Shared<T> {
    /// The calls of a waker whose word is a holder's count ([`Self::into_raw`]).
    const WAKER: RawWakerVTable = RawWakerVTable::new(
        Self::waker_clone,
        Self::waker_wake,
        Self::waker_wake_by_ref,
        Self::waker_drop,
    );

    /// A waker that wakes the value and holds it: this holder's count is the waker's, so making it
    /// asks the heap nothing, and each clone of it takes a count of its own.
    pub fn into_waker(this: Self) -> Waker {
        // SAFETY: the word is this holder's count, handed over once, and each call of `WAKER`
        // keeps a waker's contract over it: a clone takes a count, a wake by value and a drop give
        // one back. `T` is `Send` and `Sync`, so any thread may.
        unsafe { Waker::from_raw(Self::raw_waker(this)) }
    }

    fn raw_waker(this: Self) -> RawWaker {
        RawWaker::new(Self::into_raw(this).as_ptr() as *const (), &Self::WAKER)
    }

    /// The value the word of a waker names.
    ///
    /// # Safety
    /// `word` is the word of a waker [`Self::raw_waker`] made.
    unsafe fn waker_value(word: *const ()) -> NonNull<T> {
        // SAFETY: the caller's: the word is the place of a held value, which is not null.
        unsafe { NonNull::new_unchecked(word as *mut T) }
    }

    unsafe fn waker_clone(word: *const ()) -> RawWaker {
        // SAFETY: a waker's contract: the waker of the word holds its count for this call.
        Self::raw_waker(unsafe { Self::another_of(Self::waker_value(word)) })
    }

    unsafe fn waker_wake(word: *const ()) {
        // SAFETY: a waker's contract: the word's count is handed over here, once.
        unsafe { Self::from_raw(Self::waker_value(word)) }.wake_held();
    }

    unsafe fn waker_wake_by_ref(word: *const ()) {
        // SAFETY: a waker's contract: the waker of the word holds the value for this call.
        unsafe { Self::waker_value(word).as_ref() }.wake_held();
    }

    unsafe fn waker_drop(word: *const ()) {
        // SAFETY: a waker's contract: the word's count is handed over here, once.
        drop(unsafe { Self::from_raw(Self::waker_value(word)) });
    }
}

/// Memory for one held value of `T`, its head written and its value not yet: of the heap
/// ([`Self::try_new`]), or a place in memory a count keeps ([`Self::placed`]). What an owner that
/// is not to be refused once it has begun takes first, writes its value in where it stays, part by
/// part where it is made of many, at [`Self::value`], so a value that names its own place or holds
/// a lock made where it stays is never whole in a frame on its way, and holds with
/// [`Self::written`]. A claim let go of before its value is written gives its memory, or its
/// count of the memory, back and drops nothing.
pub struct SharedClaim<T> {
    at: NonNull<Held<T>>,
}

/// The memory of one held `T` as a field of a value that lays it out beside others
/// ([`SharedClaim::in_place`]): a value placed in counted memory then lies where its owner's type
/// puts it, its offset and its size the compiler's, with no span of its own laid out apart. Any
/// bytes are one, so an owner taken zeroed holds it vacant, and its owner's drop drops nothing of
/// it: the value's last holder does.
#[repr(transparent)]
pub struct SharedPlace<T>(core::mem::MaybeUninit<Held<T>>);

impl<T> SharedPlace<T> {
    /// Where the value of the place at `place` is written: the place a claim of it answers
    /// ([`SharedClaim::value`]), for an owner that writes a part of the value before the place is
    /// claimed. The claim writes its head alone, so what was written of the value stands. Nothing is
    /// read or written here.
    ///
    /// # Safety
    /// `place` lies inside memory its caller may address, aligned for a `SharedPlace<T>`; nothing
    /// of it need be written.
    pub unsafe fn value_in(place: NonNull<Self>) -> NonNull<T> {
        let held = place.cast::<Held<T>>();
        // SAFETY: the caller's: the value's place lies inside the held one's, so it is not null; no
        // reference to the unwritten value is made.
        unsafe { NonNull::new_unchecked(ptr::addr_of_mut!((*held.as_ptr()).value)) }
    }
}

impl<T> SharedClaim<T> {
    /// The memory of one held `T`, or `None` when the heap refuses it.
    pub fn try_new() -> Option<Self> {
        let head = box_head(Shared::<T>::layout(), Shared::<T>::last_boxed)?;
        Some(Self { at: head.cast() })
    }

    /// The place at `at` in memory `memory` keeps, a count of which it takes, for one held `T`
    /// not yet written: what [`Shared::placed`] writes a value it is handed in.
    ///
    /// # Safety
    /// As [`Shared::placed`]'s.
    pub unsafe fn placed(at: NonNull<u8>, memory: &KeptHold) -> Self {
        // SAFETY: the caller's: `at` is free for the head of a `Held<T>`.
        unsafe { place_head(at.cast(), memory, Shared::<T>::last_placed) };
        Self { at: at.cast() }
    }

    /// The place `place` in memory `memory` keeps, a count of which it takes, for one held `T`
    /// not yet written: [`Self::placed`] at a place whose type is the value's own, so its
    /// alignment and its size are the held value's by construction.
    ///
    /// # Safety
    /// `place` is valid for writes of a `SharedPlace<T>`, and nothing else uses it while a count
    /// of `memory` is held; its memory holds `place`.
    pub unsafe fn in_place(place: NonNull<SharedPlace<T>>, memory: &KeptHold) -> Self {
        // SAFETY: the caller's; a `SharedPlace<T>` is a `Held<T>`'s bytes (`repr(transparent)`
        // over a `MaybeUninit` of one), so it is aligned and large enough for one.
        unsafe { Self::placed(place.cast(), memory) }
    }

    /// Where the value is written: inside the claimed memory, after its head. Nothing is read
    /// through it until the value is written whole.
    pub fn value(&self) -> NonNull<T> {
        // SAFETY: `at` holds a `Held<T>` whose head is written, this claim's alone, so the place
        // of its value lies inside it and is not null; no reference to the unwritten value is made.
        unsafe { NonNull::new_unchecked(ptr::addr_of_mut!((*self.at.as_ptr()).value)) }
    }

    /// The first holder of the value written at [`Self::value`], where it stays: the value is
    /// dropped by its last holder, and its memory, or the count of it, given back after it.
    ///
    /// # Safety
    /// A whole `T` was written at [`Self::value`].
    pub unsafe fn written(self) -> Shared<T> {
        let value = self.value();
        // The memory is the value's from here: the claim's own drop gives none of it back.
        core::mem::forget(self);
        // SAFETY: the head's count of one holder, written with the claim, is handed over once; the
        // value's last holder may run on any thread, which `Owed` allows only where `T` is sent.
        Shared(unsafe { Owed::from_raw(value) })
    }

    /// The first holder of the value this claim is of, handed out before the value is written: for
    /// an owner whose own place is written with the claim's and whose value is made later. The value
    /// has no holder until [`Shared::keep_promise`], so a holder taken while one is left
    /// ([`Shared::retain_live`], [`SharedWeak::upgrade`]) is refused until then.
    ///
    /// # Safety
    /// Called once, of a claim of a place in counted memory, whose weak holders hold that memory and
    /// may be taken of the holder at once. The holder is not cloned, dropped or read through until
    /// the holder [`Self::written`] answers of this claim is handed to [`Shared::keep_promise`];
    /// only the address it names ([`Shared::as_ptr`]) is read.
    pub unsafe fn promise(&self) -> Shared<T> {
        let value = self.value();
        // SAFETY: the claim's head is written and its count is as it was made, of the holder made
        // here, which the caller keeps from any use until the count begins.
        unsafe { HeldAt::<T>::count(value).as_ref().hold_back() };
        // SAFETY: the one count the head is of is this holder's; `Self::written`'s holder is taken
        // back by `Shared::keep_promise` and gives none back.
        Shared(unsafe { Owed::from_raw(value) })
    }
}

impl<T: RetiresFirst> SharedClaim<T> {
    /// The place at `at` as [`Self::placed`] claims it, its value's last holder retiring the
    /// value's children before the value is dropped ([`Shared::placed_retiring_first`]).
    ///
    /// # Safety
    /// As [`Shared::placed`]'s.
    pub unsafe fn placed_retiring_first(at: NonNull<u8>, memory: &KeptHold) -> Self {
        // SAFETY: the caller's: `at` is free for the head of a `Held<T>`.
        unsafe { place_head(at.cast(), memory, Shared::<T>::last_placed_retiring) };
        Self { at: at.cast() }
    }

    /// The place `place` as [`Self::in_place`] claims it, its value's last holder retiring the
    /// value's children before the value is dropped.
    ///
    /// # Safety
    /// As [`Self::in_place`]'s.
    pub unsafe fn in_place_retiring_first(
        place: NonNull<SharedPlace<T>>,
        memory: &KeptHold,
    ) -> Self {
        // SAFETY: the caller's; a `SharedPlace<T>` is a `Held<T>`'s bytes, as in `Self::in_place`.
        unsafe { Self::placed_retiring_first(place.cast(), memory) }
    }
}

impl<T> Drop for SharedClaim<T> {
    fn drop(&mut self) {
        // SAFETY: the claim's head is written and its value never was: the count of the memory
        // the place lies in (`place_head`) is taken out of it once, here, and nothing reads the
        // head after.
        let memory = unsafe { ptr::addr_of!((*self.at.as_ptr()).head.memory).read() };
        if memory.is_none() {
            // SAFETY: the memory `box_head` allocated for `Shared::<T>::layout`, given back once.
            unsafe { free_boxed(self.at.cast(), Shared::<T>::layout()) };
        }
        drop(memory);
    }
}

/// A holder of a held value that keeps no count of the value, only of where it lies: the value is
/// dropped by its last [`Shared`] whatever holders of this kind are left, and [`Self::upgrade`]
/// takes a holder of it while one is left. A value placed in counted memory is kept here as a
/// count of that memory, so its place and its count there stand until the last of these lets go,
/// as an `Arc`'s count stands for its `Weak`s, and its place names no later value. A value of the
/// heap has no memory apart from it to keep, and is held here by a count of the value itself.
/// Sent and shared as a [`Shared`] is (`wz_own::Owed`).
pub struct SharedWeak<T>(Owed<WeakAt<T>>);

/// Where the count a weak holder of a held `T` holds lies: the count of the memory the value is
/// placed in, or the value's own for a value of the heap.
struct WeakAt<T>(PhantomData<T>);

// SAFETY: every value a weak holder is made for lies in a `Held<T>` (`Shared::downgrade`), whose
// head stands while the count named here is held: the memory's count keeps the memory the head
// lies in, and the value's own count keeps the whole. The head's memory is written once, when the
// value is placed, and its last holder only copies it out (`end_placed`), so the count it names is
// read here after the value went as well. The memory's last run gives back memory no weak holder
// reads after; the value's own drops a value none reads but through a holder of it.
unsafe impl<T> CountLayout for WeakAt<T> {
    type Target = T;

    fn count(value: NonNull<T>) -> NonNull<Kept> {
        // SAFETY: as the implementation's: the value lies in a `Held<T>` whose head stands.
        unsafe {
            let held = Shared::<T>::held_of(value);
            match &*ptr::addr_of!((*held.as_ptr()).head.memory) {
                Some(memory) => memory.kept(),
                None => held.cast(),
            }
        }
    }
}

impl<T> Shared<T> {
    /// A holder of where the value lies that keeps no count of the value ([`SharedWeak`]).
    pub fn downgrade(this: &Self) -> SharedWeak<T> {
        // SAFETY: this holder keeps the value and its head standing, so the count the weak holder
        // takes is held for the call: the memory's by the value, the value's own by this holder.
        // A weak holder hands out only holders of the value, as `Shared` is sent.
        SharedWeak(unsafe { Owed::another_of(Self::as_ptr(this)) })
    }
}

impl<T> SharedWeak<T> {
    /// A holder of the value while one is left; `None` once its last holder let go.
    pub fn upgrade(&self) -> Option<Shared<T>> {
        // SAFETY: the value's place stands while this holds the count `WeakAt` names: the
        // memory it is placed in, or the value itself.
        unsafe { Shared::retain_live(self.0.at()) }
    }

    /// What `read` reads of the value while a holder of it is left; `None` once its last holder let
    /// go. No count is taken for it in a build of one thread, where nothing but `read` runs while it
    /// reads ([`ONE_THREAD_LETS_GO`]); elsewhere the value is held for as long, as another thread may
    /// let go of its last holder at any time.
    ///
    /// # Safety
    /// `read` lets go of no holder of the value, and runs nothing that may: no call of the program's.
    #[inline(always)]
    pub unsafe fn read<R>(&self, read: impl FnOnce(&T) -> R) -> Option<R> {
        if !ONE_THREAD_LETS_GO {
            return self.upgrade().map(|held| read(&held));
        }
        let value = self.0.at();
        // SAFETY: the value's place stands while this holds the count `WeakAt` names, its count of
        // holders with it.
        if unsafe { HeldAt::<T>::count(value).as_ref() }.holders() == 0 {
            return None;
        }
        // SAFETY: a holder is left, on the one thread there is, which lets go of none while it
        // reads (the caller's), so the value stands whole for the read.
        Some(read(unsafe { value.as_ref() }))
    }

    /// Where the value lies, whether or not it is still held.
    pub fn as_ptr(this: &Self) -> NonNull<T> {
        this.0.at()
    }
}

impl<T> Clone for SharedWeak<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};
    use wz_own::Under;

    /// Counts its drops in the cell it names.
    struct Counted<'a>(&'a Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A waker made of a holder wakes the value and holds it: a clone of it does as well, a wake by
    /// value and a drop each let one holder go, and the last drops the value. Turned red by a
    /// clone that counts nothing, a wake by value that keeps its count, or a wake that wakes nothing.
    #[test]
    fn a_waker_of_a_holder_counts_and_wakes_what_it_holds() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Default)]
        struct Woken(AtomicUsize);
        impl HeldWake for Woken {
            fn wake_held(&self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let held = Shared::try_boxed(Woken::default()).ok().expect("room");
        let woken = || (*held).0.load(Ordering::SeqCst);
        let waker = Shared::into_waker(held.clone());
        assert_eq!(Shared::holders(&held), 2, "the waker holds the value");
        let clone = waker.clone();
        assert_eq!(Shared::holders(&held), 3, "and its clone");
        clone.wake_by_ref();
        assert_eq!((woken(), Shared::holders(&held)), (1, 3));
        clone.wake();
        assert_eq!((woken(), Shared::holders(&held)), (2, 2));
        drop(waker);
        assert_eq!((woken(), Shared::holders(&held)), (2, 1));
    }

    // SAFETY: the tests share a `Counted` on one thread only.
    unsafe impl Send for Counted<'_> {}
    // SAFETY: as `Send`.
    unsafe impl Sync for Counted<'_> {}

    /// What the memory's last count does in these tests: it records that it ran.
    static GIVEN_BACK: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    unsafe fn record_given_back(_kept: NonNull<Kept>) {
        GIVEN_BACK.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// A value of the heap is dropped once, by the last of its holders, whichever goes last. Turned
    /// red by a clone that takes no count, or a drop that gives none back.
    #[test]
    fn a_boxed_value_is_dropped_by_its_last_holder() {
        let drops = Cell::new(0);
        let Ok(first) = Shared::try_boxed(Counted(&drops)) else {
            panic!("the heap has room");
        };
        let second = first.clone();
        assert_eq!(Shared::holders(&second), 2, "the clone took a count");
        drop(first);
        assert_eq!(Shared::holders(&second), 1, "the drop gave its count back");
        assert_eq!(drops.get(), 0, "a holder is left");
        assert!(core::ptr::eq((*second).0, &drops));
        drop(second);
        assert_eq!(drops.get(), 1, "dropped once, by the last");
    }

    /// A value written where it stays is reached there, held by one holder, and dropped by its last.
    /// Turned red by a holder of another place than the one written, or a count that starts past one.
    #[test]
    fn a_value_written_in_its_memory_is_dropped_by_its_last_holder() {
        let drops = Cell::new(0);
        let mut at = core::ptr::null();
        // SAFETY: the value is written whole.
        let held = unsafe {
            Shared::try_boxed_with(|place| at = core::ptr::from_ref(place.write(Counted(&drops))))
        };
        let held = held.expect("CONTROL: the heap has room");
        assert!(core::ptr::eq(at, &*held));
        assert_eq!((Shared::holders(&held), drops.get()), (1, 0));
        drop(held);
        assert_eq!(drops.get(), 1);
    }

    /// A holder handed out as its value's place keeps its count until it is taken back, once, and
    /// another taken while it is out is a count of its own: what a waker's word holds. Turned red
    /// by a hand out that gives its count back, a take back that takes another, or another that
    /// takes none.
    #[test]
    fn a_holder_handed_out_as_its_place_keeps_its_count() {
        let drops = Cell::new(0);
        let Ok(first) = Shared::try_boxed(Counted(&drops)) else {
            panic!("the heap has room");
        };
        let kept = first.clone();
        let at = Shared::into_raw(first);
        assert_eq!(at, Shared::as_ptr(&kept), "the value's place");
        assert_eq!(
            Shared::holders(&kept),
            2,
            "the count went out with the place"
        );
        // SAFETY: the place was handed out above with a count, which `kept` keeps standing.
        let another = unsafe { Shared::another_of(at) };
        assert_eq!(Shared::holders(&kept), 3, "another took a count of its own");
        drop(another);
        // SAFETY: the count handed out above, taken back once.
        let back = unsafe { Shared::from_raw(at) };
        assert_eq!(Shared::holders(&back), 2, "taken back, no count taken");
        drop(back);
        drop(kept);
        assert_eq!(drops.get(), 1, "dropped once, by the last");
    }

    /// A placed value holds a count of its memory: the memory is given back only once the value's
    /// last holder and the memory's own holder have both let go, in either order, and the value is
    /// dropped once, where it lies. Turned red by a placed value that takes no count of its memory,
    /// or by one that gives it back before its own last holder.
    #[test]
    fn a_placed_value_keeps_its_memory_until_its_last_holder() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        assert!(Shared::<Counted<'_>>::layout().size() <= core::mem::size_of_val(&room));
        let (memory, hold) = memory_of(record_given_back);
        let before = GIVEN_BACK.load(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: the room is aligned for a `u64`, which is at least the `Held`'s alignment, holds
        // its bytes, and is used by nothing else while the value lives.
        let value =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), &hold) };
        let held = value.clone();
        // The memory's own holder lets go first.
        drop(hold);
        assert_eq!(
            GIVEN_BACK.load(core::sync::atomic::Ordering::SeqCst),
            before,
            "the placed value keeps the memory"
        );
        drop(value);
        assert_eq!(drops.get(), 0);
        drop(held);
        assert_eq!(drops.get(), 1, "dropped once, where it lies");
        assert_eq!(
            GIVEN_BACK.load(core::sync::atomic::Ordering::SeqCst),
            before + 1,
            "the last holder gives the memory back"
        );
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A holder reached by the value's place alone takes a count while a holder is left, and the
    /// value is dropped by the last of them; once it was, its place, which still stands, is not
    /// held again. Turned red by a `retain_live` that takes a count from no holder, or by a
    /// value found at another offset than the one `placed` wrote it at.
    #[test]
    fn a_value_reached_by_its_place_is_held_only_while_a_holder_is_left() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let first =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), &hold) };
        let at = Shared::as_ptr(&first);
        // SAFETY: `at` is the value's place, whose room stands for the whole test.
        let reached = unsafe { Shared::<Counted<'_>>::retain_live(at) }.expect("a holder is left");
        assert!(Shared::ptr_eq(&first, &reached));
        assert!(
            core::ptr::eq((*reached).0, &drops),
            "the value read where it lies"
        );
        let counted = reached.clone();
        drop(first);
        drop(reached);
        assert_eq!(drops.get(), 0, "the reached holder's clone is left");
        drop(counted);
        assert_eq!(drops.get(), 1, "dropped once, by the last");
        // SAFETY: the room still stands, though no holder is left.
        assert!(unsafe { Shared::<Counted<'_>>::retain_live(at) }.is_none());
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value made from the place it is written at lies at the place it was handed. Turned red by
    /// a place handed to the maker other than the one the value is read at.
    #[test]
    fn a_value_made_from_its_place_lies_there() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let claim =
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), &hold) };
        let handed = claim.value();
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { handed.as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above.
        let made = unsafe { claim.written() };
        assert_eq!(handed, Shared::as_ptr(&made), "made where it lies");
        drop(made);
        assert_eq!(drops.get(), 1);
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value more aligned than its head.
    #[repr(align(32))]
    struct Wide(u8);

    /// A held value starts with its count, its value after the head at its own alignment, boxed or
    /// placed alike: the count is read where a holder that keeps only it looks. Turned red by a
    /// head written after the value, or a value written elsewhere than `as_ptr` reads it.
    #[test]
    fn a_held_value_lies_after_its_head_at_its_own_alignment() {
        let head = core::mem::size_of::<Head>();
        assert_eq!(core::mem::offset_of!(Held<Wide>, head), 0);
        assert_eq!(
            core::mem::offset_of!(Held<Wide>, value),
            head.next_multiple_of(32)
        );
        let Ok(boxed) = Shared::try_boxed(Wide(3)) else {
            panic!("the heap has room");
        };
        assert_eq!((*boxed).0, 3);
        assert_eq!(Shared::as_ptr(&boxed).as_ptr() as usize % 32, 0);
        assert_eq!(
            Shared::kept(&boxed).as_ptr() as usize + core::mem::offset_of!(Held<Wide>, value),
            Shared::as_ptr(&boxed).as_ptr() as usize
        );
        assert_eq!(Shared::holders(&boxed), 1);
        let mut room = MaybeUninit::<[Wide; 4]>::uninit();
        assert!(Shared::<Wide>::layout().size() <= core::mem::size_of_val(&room));
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: the room is aligned for a `Wide`, which is the `Held`'s alignment, holds its
        // bytes, and is used by nothing else while the value lives.
        let placed = unsafe { Shared::placed(NonNull::from(&mut room).cast(), Wide(5), &hold) };
        assert_eq!((*placed).0, 5);
        // SAFETY: the memory is live; the placed value holds a count of it beside its own.
        assert_eq!(unsafe { memory.as_ref() }.holders(), 2);
        drop(placed);
        // SAFETY: as above.
        assert_eq!(unsafe { memory.as_ref() }.holders(), 1);
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value more aligned than its head that records how often it was dropped and where.
    #[repr(align(64))]
    struct WideDrop<'a>(&'a Cell<(usize, usize)>);

    impl Drop for WideDrop<'_> {
        fn drop(&mut self) {
            let (drops, _) = self.0.get();
            self.0.set((drops + 1, self as *const Self as usize));
        }
    }

    /// The last holder of a value drops it once, at its own place past the head, whether it was
    /// boxed or placed: the end is handed the value's offset and its type's own drop. Turned red
    /// by an end handed the head's place, an offset other than the value's, or a drop of another
    /// type.
    #[test]
    fn a_value_aligned_past_its_head_is_dropped_once_where_it_lies() {
        let seen = Cell::new((0, 0));
        let Ok(boxed) = Shared::try_boxed(WideDrop(&seen)) else {
            panic!("the heap has room");
        };
        let at = Shared::as_ptr(&boxed).as_ptr() as usize;
        drop(boxed);
        assert_eq!(
            seen.get(),
            (1, at),
            "dropped once, where the boxed value lies"
        );
        let mut room = MaybeUninit::<[WideDrop<'_>; 4]>::uninit();
        assert!(Shared::<WideDrop<'_>>::layout().size() <= core::mem::size_of_val(&room));
        let start = NonNull::from(&mut room).cast::<u8>();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: the room is aligned for a `WideDrop`, which is the `Held`'s alignment, holds
        // its bytes, and is used by nothing else while the value lives.
        let placed = unsafe { Shared::placed(start, WideDrop(&seen), &hold) };
        let at = Shared::as_ptr(&placed).as_ptr() as usize;
        assert_eq!(
            at - start.as_ptr() as usize,
            core::mem::offset_of!(Held<WideDrop<'_>>, value),
            "the value lies past its head"
        );
        drop(placed);
        assert_eq!(
            seen.get(),
            (2, at),
            "dropped once, where the placed value lies"
        );
        // SAFETY: the memory is live; its own holder's count is all that is left.
        assert_eq!(unsafe { memory.as_ref() }.holders(), 1);
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A holder is the address of its value: the value is read there, and the count its clones and
    /// drops move is the one its head keeps, before the value. Turned red by a holder that keeps
    /// its head's address, or by a clone or a drop that counts in another place.
    #[test]
    fn a_holder_is_its_values_address_and_counts_in_its_head() {
        let Ok(first) = Shared::try_boxed(Wide(9)) else {
            panic!("the heap has room");
        };
        assert_eq!(
            core::mem::size_of::<Shared<Wide>>(),
            core::mem::size_of::<usize>()
        );
        assert_eq!(first.0.at(), Shared::as_ptr(&first));
        assert!(core::ptr::eq(&*first, Shared::as_ptr(&first).as_ptr()));
        let kept = Shared::kept(&first);
        assert_eq!(
            kept.as_ptr() as usize + core::mem::offset_of!(Held<Wide>, value),
            Shared::as_ptr(&first).as_ptr() as usize
        );
        let second = first.clone();
        // SAFETY: a holder is left, so the count is live.
        assert_eq!(unsafe { kept.as_ref() }.holders(), 2);
        drop(first);
        // SAFETY: as above.
        assert_eq!(unsafe { kept.as_ref() }.holders(), 1);
        assert_eq!((*second).0, 9, "the value is read where it lies");
    }

    /// A claimed value is made where its claim's memory lies and is dropped once, by its last
    /// holder, its memory given back after it. Turned red by a value written elsewhere than the
    /// claim's memory, or by a last holder that drops nothing (`SharedClaim::try_new` writing a
    /// head whose last holder runs anything but `last_boxed`).
    #[test]
    fn a_claimed_value_is_made_where_its_claim_lies_and_dropped_by_its_last_holder() {
        let drops = Cell::new(0);
        let claim = SharedClaim::<Counted<'_>>::try_new().expect("the heap has room");
        let handed = claim.value();
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { handed.as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above.
        let made = unsafe { claim.written() };
        assert_eq!(handed, Shared::as_ptr(&made), "made where it lies");
        let held = made.clone();
        drop(made);
        assert_eq!(drops.get(), 0, "a holder is left");
        drop(held);
        assert_eq!(drops.get(), 1, "dropped once, by the last");
    }

    /// A holder promised before its value is made is the value's one holder once it is: no holder is
    /// taken of the value before, by its place or by a weak holder, and the promised one drops it.
    /// Turned red by a promise that leaves the claim's count standing (`SharedClaim::promise`), or a
    /// kept promise that counts both holders (the value is never dropped).
    #[test]
    fn a_promised_holder_is_the_one_holder_of_its_value_once_it_is_made() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let claim =
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), &hold) };
        // SAFETY: promised once, and the holder is used below only once the promise is kept.
        let promised = unsafe { claim.promise() };
        let weak = Shared::downgrade(&promised);
        assert!(weak.upgrade().is_none(), "nothing to hold yet");
        // SAFETY: the room stands for the whole test, and the value's head lies in it.
        assert!(unsafe { Shared::retain_live(Shared::as_ptr(&promised)) }.is_none());
        // SAFETY: the claim's place, written whole once.
        unsafe { claim.value().as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above, and the promise made of the claim is kept once.
        unsafe { Shared::keep_promise(claim.written()) };
        assert_eq!(Shared::holders(&promised), 1, "the promised one alone");
        drop(weak.upgrade().expect("CONTROL: a holder is left"));
        assert_eq!(drops.get(), 0);
        drop(promised);
        assert_eq!(drops.get(), 1, "dropped once, by the promised holder");
        assert!(weak.upgrade().is_none());
        drop((weak, hold));
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// Counted in `NOTED_DROPS` when dropped, whatever bytes it lies in: it has none.
    struct Noted;

    static NOTED_DROPS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    impl Drop for Noted {
        fn drop(&mut self) {
            NOTED_DROPS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A claim let go of before its value is made drops no value; the CONTROL, a claim whose value
    /// is made, has that value dropped by its last holder. Turned red by a claim's drop that drops
    /// the value it never held in place (`ptr::drop_in_place` before `free_boxed` in
    /// `SharedClaim`'s drop): the count then reads one before the control.
    #[test]
    fn a_claim_let_go_of_before_its_value_is_made_drops_no_value() {
        let claim = SharedClaim::<Noted>::try_new().expect("the heap has room");
        drop(claim);
        assert_eq!(
            NOTED_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            0,
            "nothing was made, so nothing was dropped"
        );
        let claim = SharedClaim::<Noted>::try_new().expect("the heap has room");
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { claim.value().as_ptr().write(Noted) };
        // SAFETY: written whole just above.
        let made = unsafe { claim.written() };
        drop(made);
        assert_eq!(
            NOTED_DROPS.load(core::sync::atomic::Ordering::SeqCst),
            1,
            "CONTROL: a made value is dropped by its last holder"
        );
    }

    /// A claim of a place in counted memory takes a count of the memory, and let go of before its
    /// value is written gives that count back and drops no value; the CONTROL, a value written and
    /// held, keeps the count until its last holder lets go. Turned red by a claim's drop that frees
    /// a place it did not allocate, keeps the memory's count, or drops the value it never held.
    #[test]
    fn a_placed_claim_let_go_of_before_its_value_is_written_gives_its_count_back() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let (memory, hold) = memory_of(given_back_unseen);
        let count = || {
            // SAFETY: the memory is live until the end of the test.
            unsafe { memory.as_ref() }.holders()
        };
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let claim =
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), &hold) };
        assert_eq!(count(), 2, "the claim holds a count of the memory");
        drop(claim);
        assert_eq!(count(), 1, "given back by the claim let go of");
        assert_eq!(
            drops.get(),
            0,
            "nothing was written, so nothing was dropped"
        );
        // SAFETY: as above.
        let claim =
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), &hold) };
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { claim.value().as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above.
        let held = unsafe { claim.written() };
        assert_eq!(count(), 2, "CONTROL: a written value keeps its count");
        drop(held);
        assert_eq!(drops.get(), 1, "CONTROL: dropped once, by its last holder");
        assert_eq!(count(), 1, "its last holder gives the count back");
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value claimed in a place laid out as a field of its owner lies in that field, holds a count
    /// of the owner's memory while it lives, and gives it back when its last holder lets go, the
    /// value dropped once. Turned red by a claim in place that writes its head anywhere but the
    /// field (`in_place` not casting the field's own pointer), or that takes no count of the memory.
    #[test]
    fn a_value_claimed_in_a_field_lies_there_and_keeps_its_memory() {
        /// An owner that lays a held value out after a field of its own.
        #[repr(C)]
        struct Owner<'a> {
            before: [u8; 3],
            place: SharedPlace<Counted<'a>>,
        }
        let drops = Cell::new(0);
        let mut owner = MaybeUninit::<Owner<'_>>::zeroed();
        let (memory, hold) = memory_of(given_back_unseen);
        let count = || {
            // SAFETY: the memory is live until the end of the test.
            unsafe { memory.as_ref() }.holders()
        };
        // SAFETY: a field of the owner, projected with no reference made, so not null.
        let place =
            unsafe { NonNull::new_unchecked(ptr::addr_of_mut!((*owner.as_mut_ptr()).place)) };
        // SAFETY: the field is the owner's, used by nothing else while the value lives, and the
        // memory's count is live until the end of the test.
        let claim = unsafe { SharedClaim::<Counted<'_>>::in_place(place, &hold) };
        assert_eq!(count(), 2, "the claim holds a count of the memory");
        let at = claim.value().as_ptr() as usize;
        let field = place.as_ptr() as usize;
        assert!(
            (field..field + core::mem::size_of::<SharedPlace<Counted<'_>>>()).contains(&at),
            "the value lies in the owner's field"
        );
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { claim.value().as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above.
        let held = unsafe { claim.written() };
        drop(held);
        assert_eq!(drops.get(), 1, "dropped once, by its last holder");
        assert_eq!(count(), 1, "its last holder gives the count back");
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// What the memory's last count does where another test reads `GIVEN_BACK`: nothing.
    unsafe fn given_back_unseen(_kept: NonNull<Kept>) {}

    /// Memory a value is placed in for a test: a count of the heap whose last runs `last`, leaked so
    /// its place stands after it, and the test's own hold of it.
    fn memory_of(last: unsafe fn(NonNull<Kept>)) -> (NonNull<Kept>, KeptHold) {
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(last))));
        // SAFETY: the count of one holder made just above is the test's, handed over once; the
        // tests run its last on their own thread.
        (memory, unsafe { KeptHold::of(memory) })
    }

    /// A parent that retires its child first, and the order its ends ran in.
    struct Parent<'a> {
        ends: &'a RefCell<Vec<&'static str>>,
        child: Cell<Option<Child<'a>>>,
    }

    /// A child that lies in its parent and reads it uncounted, and what a reach of its parent
    /// answered while it retired.
    struct Child<'a> {
        parent: Under<Parent<'a>>,
        reached: &'a Cell<Option<bool>>,
    }

    impl RetiresFirst for Parent<'_> {
        fn retire_children(&self) {
            drop(self.child.take());
        }
    }

    impl Drop for Parent<'_> {
        fn drop(&mut self) {
            self.ends.borrow_mut().push("parent");
        }
    }

    impl Drop for Child<'_> {
        fn drop(&mut self) {
            // SAFETY: the parent's place stands while its child does: it retires the child first.
            let reach = unsafe { Shared::<Parent<'_>>::retain_live(self.parent.as_ptr()) };
            self.reached.set(Some(reach.is_some()));
            // A holder taken here would end the parent again when let go: it is kept, so the
            // test's assertion, not a second end, reports it.
            core::mem::forget(reach);
            self.parent.ends.borrow_mut().push("child");
        }
    }

    /// The parent `parent` is given a child, a second holder is let go of and then the last:
    /// the order the ends ran in, and what the child's reach of its parent answered.
    fn retire_then_end<'a>(parent: Shared<Parent<'a>>, reached: &'a Cell<Option<bool>>) {
        // SAFETY: the child lies in the parent, which retires it before it goes, and reads it
        // shared alone.
        let under = unsafe { Under::of(Shared::as_ptr(&parent)) };
        parent.child.set(Some(Child {
            parent: under,
            reached,
        }));
        let other = parent.clone();
        drop(parent);
        assert!(
            other.ends.borrow().is_empty(),
            "a holder is left: nothing retired"
        );
        assert_eq!(Shared::holders(&other), 1, "the child counts nothing");
        drop(other);
    }

    /// A value placed to retire its children first retires them in its last holder's run, at no
    /// holder left and before it is dropped, and a reach of it then is refused: its child reads it
    /// whole, and no door holds it meanwhile. Turned red by a last run that drops the value first
    /// (the ends read parent, child), by a walk run while a holder is left, or by a reach taken at
    /// no holder.
    #[test]
    fn a_placed_parent_retires_its_child_at_no_holder_before_it_is_dropped() {
        let ends = RefCell::new(Vec::new());
        let reached = Cell::new(None);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        assert!(Shared::<Parent<'_>>::layout().size() <= core::mem::size_of_val(&room));
        let (memory, hold) = memory_of(given_back_unseen);
        let value = Parent {
            ends: &ends,
            child: Cell::new(None),
        };
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let parent =
            unsafe { Shared::placed_retiring_first(NonNull::from(&mut room).cast(), value, &hold) };
        retire_then_end(parent, &reached);
        assert_eq!(*ends.borrow(), ["child", "parent"], "the child first");
        assert_eq!(
            reached.get(),
            Some(false),
            "no reach holds a retiring parent"
        );
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value of its last holder's that says it stands on is left where it lies once its children
    /// retired, its memory held and no reach of it taken, and is dropped once by the end asked of it
    /// (`Shared::end_stood`), which gives the memory back. Turned red by a last run that drops the
    /// value whatever it says, or by an end that keeps the count of the memory.
    #[test]
    fn a_value_that_stands_on_past_its_last_holder_is_ended_once_where_it_lies() {
        struct Stands<'a>(&'a RefCell<Vec<&'static str>>);
        impl RetiresFirst for Stands<'_> {
            fn retire_children(&self) {
                self.0.borrow_mut().push("retired");
            }

            fn stands_on(&self) -> bool {
                true
            }
        }
        impl Drop for Stands<'_> {
            fn drop(&mut self) {
                self.0.borrow_mut().push("dropped");
            }
        }

        let ends = RefCell::new(Vec::new());
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        assert!(Shared::<Stands<'_>>::layout().size() <= core::mem::size_of_val(&room));
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let held = unsafe {
            Shared::placed_retiring_first(NonNull::from(&mut room).cast(), Stands(&ends), &hold)
        };
        let at = Shared::as_ptr(&held);
        drop(held);
        assert_eq!(*ends.borrow(), ["retired"], "left where it lies");
        // SAFETY: the memory's count stands: the test's own hold of it is dropped last.
        let holders = || unsafe { memory.as_ref() }.holders();
        assert_eq!(holders(), 2, "its memory is held");
        // SAFETY: the value's place stands, as above.
        assert!(unsafe { Shared::retain_live(at) }.is_none(), "no reach");
        // SAFETY: the value stood on past its last holder, and is ended once, here.
        unsafe { Shared::end_stood(at) };
        assert_eq!(*ends.borrow(), ["retired", "dropped"]);
        assert_eq!(holders(), 1, "its memory given back");
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value claimed in a field of its owner to retire its children first, the engine's way into
    /// its image, retires them as one placed whole does. Turned red by `in_place_retiring_first`
    /// claiming the place with the plain last run (the child is dropped after the parent).
    #[test]
    fn a_parent_claimed_in_a_field_retires_its_child_before_it_is_dropped() {
        let ends = RefCell::new(Vec::new());
        let reached = Cell::new(None);
        let mut place = MaybeUninit::<SharedPlace<Parent<'_>>>::zeroed();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: the place is a `SharedPlace` of the value's type, used by nothing else while the
        // value lives, and the memory's count is live until the end of the test.
        let claim = unsafe {
            SharedClaim::<Parent<'_>>::in_place_retiring_first(
                NonNull::from(&mut place).cast(),
                &hold,
            )
        };
        let value = Parent {
            ends: &ends,
            child: Cell::new(None),
        };
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { claim.value().as_ptr().write(value) };
        // SAFETY: written whole just above.
        retire_then_end(unsafe { claim.written() }, &reached);
        assert_eq!(*ends.borrow(), ["child", "parent"], "the child first");
        assert_eq!(
            reached.get(),
            Some(false),
            "no reach holds a retiring parent"
        );
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A reach by the value's place refused once no holder is left leaves the count at no holder:
    /// each refusal gives back nothing, so a later reach is refused too and nothing is dropped or
    /// given back twice. Turned red by a refused reach that makes a holder and lets go of it (the
    /// count wraps to its ceiling, and the next reach takes a holder of a dropped value).
    #[test]
    fn a_refused_reach_leaves_the_count_at_no_holder() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let value =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), &hold) };
        let at = Shared::as_ptr(&value);
        // SAFETY: the room stands for the whole test, and the value's head lies in it.
        let count = || {
            unsafe { Shared::<Counted<'_>>::held_of(at).as_ref() }
                .head
                .kept
                .holders()
        };
        drop(value);
        assert_eq!(drops.get(), 1, "CONTROL: the last holder dropped it");
        for _ in 0..2 {
            // SAFETY: the room still stands, though no holder is left.
            assert!(unsafe { Shared::<Counted<'_>>::retain_live(at) }.is_none());
            assert_eq!(count(), 0, "the refusal gave nothing back");
        }
        assert_eq!(drops.get(), 1, "dropped once");
        // The memory's own holder lets go, its last.
        drop(hold);
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// The count of a placed value, read where its head lies.
    ///
    /// # Safety
    /// `at` is the place of a held value whose memory stands.
    unsafe fn count_at(at: NonNull<Counted<'_>>) -> usize {
        // SAFETY: the caller's.
        unsafe { Shared::<Counted<'_>>::held_of(at).as_ref() }
            .head
            .kept
            .holders()
    }

    /// Every way a holder is taken and let go of, in orders drawn from fixed seeds, against a model
    /// of one integer: after each step the count is the model's, the value is dropped once and only
    /// when the model reaches no holder, the memory's count is let go of then and not before, and a
    /// reach by the place is refused exactly when the model has no holder, taking nothing. Turned
    /// red by any take or release that moves the count apart from the holders made and let go of
    /// (a refused reach that builds a holder and drops it, a clone that takes none), or a value
    /// dropped or memory given back at another step than the model's.
    #[test]
    fn the_count_follows_the_holders_in_every_order_of_takes_and_releases() {
        /// The next draw of a xorshift generator: the orders are the same on every run.
        fn next(state: &mut u64) -> u64 {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            *state
        }
        for seed in 1..=64u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let drops = Cell::new(0);
            let mut room = MaybeUninit::<[u64; 16]>::uninit();
            let (memory, hold) = memory_of(given_back_unseen);
            // SAFETY: the memory's count is leaked, so its place stands for the whole run.
            let memory_count = || unsafe { memory.as_ref() }.holders();
            // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
            let first =
                unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), &hold) };
            // The memory's own holder lets go; the value holds a count of it.
            drop(hold);
            let at = Shared::as_ptr(&first);
            let mut holders = alloc::vec![first];
            for step in 0..256 {
                let model = holders.len();
                match next(&mut state) % 4 {
                    // A clone of a holder left.
                    0 if model > 0 => {
                        let pick = (next(&mut state) as usize) % model;
                        holders.push(holders[pick].clone());
                    }
                    // A reach by the place alone, refused once no holder is left.
                    1 => {
                        // SAFETY: the room stands for the whole run.
                        let reached = unsafe { Shared::<Counted<'_>>::retain_live(at) };
                        assert_eq!(reached.is_some(), model > 0, "seed {seed} step {step}");
                        holders.extend(reached);
                    }
                    // A reach by the place alone, let go of at once: it gives back what it took.
                    2 => {
                        // SAFETY: the room stands for the whole run.
                        let reached = unsafe { Shared::<Counted<'_>>::retain_live(at) };
                        assert_eq!(reached.is_some(), model > 0, "seed {seed} step {step}");
                        drop(reached);
                    }
                    // A holder let go of.
                    _ if model > 0 => {
                        let pick = (next(&mut state) as usize) % model;
                        drop(holders.swap_remove(pick));
                    }
                    _ => {}
                }
                let model = holders.len();
                // SAFETY: the room stands for the whole run.
                assert_eq!(unsafe { count_at(at) }, model, "seed {seed} step {step}");
                assert_eq!(
                    drops.get(),
                    usize::from(model == 0),
                    "seed {seed} step {step}"
                );
                assert_eq!(
                    memory_count(),
                    usize::from(model > 0),
                    "seed {seed} step {step}"
                );
            }
            drop(holders);
            assert_eq!(drops.get(), 1, "seed {seed}: dropped once");
            assert_eq!(memory_count(), 0, "seed {seed}: the memory let go of");
            // SAFETY: the count gave its place up; the box is taken back once, here.
            drop(unsafe { Box::from_raw(memory.as_ptr()) });
        }
    }

    /// A weak holder of a placed value keeps a count of the memory the value lies in and none of
    /// the value: the value is dropped by its last holder, no holder is taken of it after, and the
    /// memory's last count is the weak holders'. Turned red by a weak holder that counts the value
    /// (the value outlives its holders) or not the memory (its count reaches zero first).
    #[test]
    fn a_weak_holder_keeps_a_placed_values_memory_and_not_the_value() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let (memory, hold) = memory_of(given_back_unseen);
        // SAFETY: the memory's count is leaked, so its place stands for the whole test.
        let count = || unsafe { memory.as_ref() }.holders();
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let value =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), &hold) };
        // The memory's own holder lets go; the value holds a count of it.
        drop(hold);
        assert_eq!(count(), 1, "CONTROL: the value's count of its memory");
        let weak = Shared::downgrade(&value);
        let other = weak.clone();
        assert_eq!(count(), 3, "each weak holder counts the memory");
        assert_eq!(
            Shared::holders(&value),
            1,
            "no weak holder counts the value"
        );
        let held = weak.upgrade().expect("a holder is left");
        assert!(Shared::ptr_eq(&held, &value));
        drop(held);
        // SAFETY: the read lets go of no holder.
        let drops_read = || unsafe { weak.read(|counted| counted.0.get()) };
        assert_eq!(drops_read(), Some(0), "read while a holder is left");
        assert_eq!(Shared::holders(&value), 1, "a read leaves no count behind");
        drop(value);
        assert_eq!(drops.get(), 1, "the last holder dropped the value");
        assert_eq!(drops_read(), None, "a dropped value is not read again");
        assert!(
            weak.upgrade().is_none(),
            "a dropped value is not held again"
        );
        assert_eq!(count(), 2, "the weak holders keep its memory");
        drop(other);
        drop(weak);
        assert_eq!(count(), 0, "the last weak holder lets the memory go");
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A weak holder of a value of the heap, which lies in no memory apart from it, keeps the
    /// value: it is dropped by the last of its holders and weak holders. Turned red by a weak
    /// holder of a heap value that takes no count at all, whose value would go under it.
    #[test]
    fn a_weak_holder_of_a_heap_value_keeps_the_value() {
        let drops = Cell::new(0);
        let Ok(value) = Shared::try_boxed(Counted(&drops)) else {
            panic!("the heap has room");
        };
        let weak = Shared::downgrade(&value);
        drop(value);
        assert_eq!(drops.get(), 0, "the weak holder keeps it");
        drop(weak.upgrade().expect("still held"));
        drop(weak);
        assert_eq!(drops.get(), 1, "dropped once, by the last");
    }
}
