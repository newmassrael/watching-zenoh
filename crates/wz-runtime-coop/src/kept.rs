// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A value kept by a count of its holders (`Shared`), in memory of the heap or in a span of
//! memory that is itself kept by a count ([`Kept`]): a session's arena, which the runtime's state
//! and its task table are placed in. The last holder drops the value; a value placed in counted
//! memory then gives back its count of that memory, and the last count of the memory gives the
//! memory back. A waker or a join handle kept past the runtime is such a holder, so what it points
//! at stands until it lets go, wherever the memory came from.

use alloc::boxed::Box;
use core::alloc::Layout;
use core::ops::Deref;
use core::ptr::{self, NonNull};

#[cfg(not(target_has_atomic = "ptr"))]
use crate::atomic::TryUpdate;
use crate::atomic::{AtomicUsize, Ordering};

/// A count past which a count taken is given straight back: no program holds that many at once, so
/// a count this high is one of holders that were forgotten, and what it keeps is kept for ever
/// rather than wrapped to no holder while one is still held.
const MOST_HOLDERS: usize = isize::MAX as usize;

/// `value` in memory of the heap, or `value` handed back when the heap refuses it: a `Box` whose
/// making a full heap does not end the program.
pub fn try_box<T>(value: T) -> Result<Box<T>, T> {
    let layout = Layout::new::<T>();
    if layout.size() == 0 {
        return Ok(Box::new(value));
    }
    let Some(at) = wz_heap::take_block(layout, false) else {
        return Err(value);
    };
    let at = at.cast::<T>();
    // SAFETY: `at` was taken for a `T` from the global allocator, as a `Box<T>`'s memory is, and
    // is written once here before the box owns it.
    unsafe {
        at.as_ptr().write(value);
        Ok(Box::from_raw(at.as_ptr()))
    }
}

/// A count of the holders of something, and what the last of them does when it lets go.
pub struct Kept {
    count: AtomicUsize,
    last: unsafe fn(NonNull<Kept>),
}

impl Kept {
    /// A count of one holder, whose last release runs `last` on the count's own place.
    pub const fn new(last: unsafe fn(NonNull<Kept>)) -> Self {
        Self {
            count: AtomicUsize::new(1),
            last,
        }
    }

    /// Take a count for another holder. Out of line, as [`Self::release`] is: a holder is taken
    /// at many places of many held types, none of them on the path a received message takes, so
    /// each place calls the one body rather than carry the exchange and its bound.
    #[inline(never)]
    pub fn retain(&self) {
        let before = self.count.fetch_add(1, Ordering::Relaxed);
        if before > MOST_HOLDERS {
            self.count.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Take a count for another holder while one is left, and say whether it was taken: a count
    /// that reached no holder stays there, so what its last holder dropped is not held again. Out
    /// of line, as [`Self::retain`] is: its exchange is a loop each place would carry whole.
    #[inline(never)]
    pub fn retain_live(&self) -> bool {
        self.count
            .try_update(Ordering::Acquire, Ordering::Relaxed, |held| match held {
                0 => None,
                held if held > MOST_HOLDERS => Some(held),
                held => Some(held.saturating_add(1)),
            })
            .is_ok()
    }

    /// Give back a count; the last one runs what the count was made with. Out of line: every
    /// holder's drop, of every held type, gives its count back through this one body.
    ///
    /// # Safety
    /// `this` is a live count the caller holds one of, given back here once; the caller reads
    /// nothing through it after.
    #[inline(never)]
    pub unsafe fn release(this: NonNull<Self>) {
        // SAFETY: the caller holds a count, so the place is live.
        let kept = unsafe { this.as_ref() };
        // Acquire on the last release orders every holder's use before what `last` drops.
        if kept.count.fetch_sub(1, Ordering::AcqRel) == 1 {
            let last = kept.last;
            // SAFETY: no holder is left, so `last` is the one user of the place.
            unsafe { last(this) }
        }
    }
}

/// One count of something kept ([`Kept`]), given back when this is dropped; the last gives what it
/// keeps back: what a value that lies in counted memory, or names a place in it, holds for as long
/// as it does.
pub struct KeptHold(NonNull<Kept>);

impl KeptHold {
    /// The hold of a count of `kept`, the caller's, which this gives back.
    ///
    /// # Safety
    /// `kept` is live and one count of it is the caller's to hand on, and what its last holder runs
    /// may be run on any thread.
    pub const unsafe fn of(kept: NonNull<Kept>) -> Self {
        Self(kept)
    }

    /// The count, for a value that takes one of its own.
    pub const fn kept(&self) -> NonNull<Kept> {
        self.0
    }
}

impl Clone for KeptHold {
    fn clone(&self) -> Self {
        // SAFETY: this hold's count keeps the place live, so another is taken of it.
        unsafe { self.0.as_ref() }.retain();
        Self(self.0)
    }
}

// SAFETY: the count is atomic, and its last release may run on whichever thread lets go last
// (`Self::of`).
unsafe impl Send for KeptHold {}
// SAFETY: a shared hold hands out nothing but the count's place and counts of it, as above.
unsafe impl Sync for KeptHold {}

impl Drop for KeptHold {
    fn drop(&mut self) {
        // SAFETY: the hold's count, given back once, here.
        unsafe { Kept::release(self.0) }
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
    memory: Option<NonNull<Kept>>,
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
/// `at` is aligned and valid for a write of a `Head`, and `memory` is live.
#[inline(never)]
unsafe fn place_head(at: NonNull<Head>, memory: NonNull<Kept>, last: unsafe fn(NonNull<Kept>)) {
    // SAFETY: the caller's: the count is live and the place free for a head.
    unsafe {
        memory.as_ref().retain();
        at.as_ptr().write(Head {
            kept: Kept::new(last),
            memory: Some(memory),
        });
    }
}

/// Give back the count of the memory a value was placed in, read before its value was dropped:
/// nothing for a value of the heap.
///
/// # Safety
/// `memory` is a count the value held, given back once.
#[inline(never)]
unsafe fn give_back(memory: Option<NonNull<Kept>>) {
    if let Some(memory) = memory {
        // SAFETY: the caller's.
        unsafe { Kept::release(memory) };
    }
}

/// Memory of the heap for a held value of `layout`, its head written, its last holder running
/// `last`: `None` when the heap refuses it.
#[inline(never)]
fn box_head(layout: Layout, last: unsafe fn(NonNull<Kept>)) -> Option<NonNull<Head>> {
    // A held value starts with its head, so its layout is never of no bytes.
    if layout.size() == 0 {
        return None;
    }
    let at = wz_heap::take_block(layout, false)?.cast::<Head>();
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
    // SAFETY: the caller's: the value is live and dropped once, here; the memory's count is read
    // before, as the memory may go with it.
    unsafe {
        let memory = (*head).memory;
        drop_value(head.cast::<u8>().add(value_at));
        give_back(memory);
    }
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
    unsafe { wz_heap::give_block(at.cast(), layout) };
}

/// A value shared by a count of its holders: one of them. Cloning takes a count, dropping gives it
/// back, and the last drops the value and gives its memory back ([`Self::try_boxed`],
/// [`Self::placed`]).
pub struct Shared<T> {
    /// Where the value lies, its count `Self::VALUE_AT` bytes before it: a holder reads its
    /// value with no arithmetic, and only a clone and a drop reach the count.
    value: NonNull<T>,
}

// SAFETY: a holder hands out only `&T` and may drop the value on whichever thread lets go last,
// as an `Arc<T>` does.
unsafe impl<T: Send + Sync> Send for Shared<T> {}
// SAFETY: as `Send`.
unsafe impl<T: Send + Sync> Sync for Shared<T> {}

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
        let Some(head) = box_head(Self::layout(), Self::last_boxed) else {
            return Err(value);
        };
        let at = head.cast::<Held<T>>();
        // SAFETY: the memory holds a `Held<T>` whose head was written; its value is written once,
        // at a place inside it, which is not null.
        unsafe {
            let place = ptr::addr_of_mut!((*at.as_ptr()).value);
            place.write(value);
            Ok(Self {
                value: NonNull::new_unchecked(place),
            })
        }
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
    /// bytes while a count of `memory` is held; `memory` is live and its memory holds `at`.
    pub unsafe fn placed(at: NonNull<u8>, value: T, memory: NonNull<Kept>) -> Self {
        let at = at.cast::<Held<T>>();
        // SAFETY: the caller's: the count is live, and the place aligned and free for a
        // `Held<T>`, whose head lies at its start and whose value is written once.
        unsafe {
            place_head(at.cast(), memory, Self::last_placed);
            let place = ptr::addr_of_mut!((*at.as_ptr()).value);
            place.write(value);
            Self {
                value: NonNull::new_unchecked(place),
            }
        }
    }

    /// The count this value is held by: what a holder that keeps only a pointer to it retains and
    /// releases ([`Kept::retain`], [`Kept::release`]).
    pub fn kept(this: &Self) -> NonNull<Kept> {
        // SAFETY: the holder's value lies in a `Held<T>`.
        unsafe { Self::held_of(this.value) }.cast()
    }

    /// The value, where it lies: what a holder that keeps no count names it by, and what
    /// [`Self::retain_live`] and [`Self::from_counted`] are handed back.
    pub fn as_ptr(this: &Self) -> NonNull<T> {
        this.value
    }

    /// Whether the two hold the same value.
    pub fn ptr_eq(this: &Self, other: &Self) -> bool {
        this.value == other.value
    }

    /// How many holders the value has now, `this` among them.
    pub fn holders(this: &Self) -> usize {
        // SAFETY: this holder keeps the count alive, and its value lies in a `Held<T>`.
        unsafe { Self::held_of(this.value).as_ref() }
            .head
            .kept
            .count
            .load(Ordering::Relaxed)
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
        // SAFETY: the caller's.
        let at = unsafe { Self::held_of(value) };
        // SAFETY: the caller's: the count's place stands, whatever it counts.
        let taken = unsafe { at.as_ref() }.head.kept.retain_live();
        // A holder is made only of a count taken: one made and let go of where none was would
        // give back a count no one took.
        if taken {
            Some(Self { value })
        } else {
            None
        }
    }

    /// A holder of the value at `value` that takes over a count already taken of it (by
    /// [`Kept::retain_live`] on [`Self::kept`], say), and gives it back when dropped.
    ///
    /// # Safety
    /// `value` is what [`Self::as_ptr`] answered of a holder of this type, and the caller hands
    /// over one count it holds of it, used by nothing else after.
    pub unsafe fn from_counted(value: NonNull<T>) -> Self {
        Self { value }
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

// A clone and a drop are out of line, one small body per held type: what each place that clones
// or drops a holder keeps is the call, not the reach from the value to its count.
impl<T> Clone for Shared<T> {
    #[inline(never)]
    fn clone(&self) -> Self {
        // SAFETY: this holder keeps the value alive, and its count stands before it.
        unsafe { Self::kept(self).as_ref() }.retain();
        Self { value: self.value }
    }
}

impl<T> Drop for Shared<T> {
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: this holder's count, given back once; nothing is read through it after.
        unsafe { Kept::release(Self::kept(self)) }
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this holder keeps the value alive.
        unsafe { self.value.as_ref() }
    }
}

/// A holder of a held value that keeps no count of the value, only of where it lies: the value is
/// dropped by its last [`Shared`] whatever holders of this kind are left, and [`Self::upgrade`]
/// takes a holder of it while one is left. A value placed in counted memory is kept here as a
/// count of that memory, so its place and its count there stand until the last of these lets go,
/// as an `Arc`'s count stands for its `Weak`s, and its place names no later value. A value of the
/// heap has no memory apart from it to keep, and is held here by a count of the value itself.
pub struct SharedWeak<T> {
    /// Where the value lies, as its holders name it.
    value: NonNull<T>,
}

// SAFETY: a weak holder hands out only holders of the value (`Shared`), which are `Send` and
// `Sync` for such a `T`, and gives back a count on whichever thread lets go.
unsafe impl<T: Send + Sync> Send for SharedWeak<T> {}
// SAFETY: as `Send`.
unsafe impl<T: Send + Sync> Sync for SharedWeak<T> {}

impl<T> Shared<T> {
    /// A holder of where the value lies that keeps no count of the value ([`SharedWeak`]).
    pub fn downgrade(this: &Self) -> SharedWeak<T> {
        let weak = SharedWeak { value: this.value };
        // SAFETY: this holder keeps the value and its head standing, so the count is live.
        unsafe { weak.count().as_ref() }.retain();
        weak
    }
}

impl<T> SharedWeak<T> {
    /// A holder of the value while one is left; `None` once its last holder let go.
    pub fn upgrade(&self) -> Option<Shared<T>> {
        // SAFETY: the value's place stands while this holds the count `Self::count` names: the
        // memory it is placed in, or the value itself.
        unsafe { Shared::retain_live(self.value) }
    }

    /// Where the value lies, whether or not it is still held.
    pub fn as_ptr(this: &Self) -> NonNull<T> {
        this.value
    }

    /// The count this holds: of the memory the value is placed in, or of the value of the heap.
    fn count(&self) -> NonNull<Kept> {
        // SAFETY: the value lies in a `Held<T>` whose head stands while a count named here is
        // held, and the head's memory is written once, when it is placed.
        unsafe {
            let held = Shared::held_of(self.value);
            ptr::addr_of!((*held.as_ptr()).head.memory)
                .read()
                .unwrap_or(held.cast())
        }
    }
}

impl<T> Clone for SharedWeak<T> {
    fn clone(&self) -> Self {
        // SAFETY: this holder's count keeps its place live, so another is taken of it.
        unsafe { self.count().as_ref() }.retain();
        Self { value: self.value }
    }
}

impl<T> Drop for SharedWeak<T> {
    fn drop(&mut self) {
        // SAFETY: this holder's count, given back once; nothing is read through it after.
        unsafe { Kept::release(self.count()) }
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
    pub unsafe fn placed(at: NonNull<u8>, memory: NonNull<Kept>) -> Self {
        // SAFETY: the caller's: the count is live, and `at` is free for the head of a `Held<T>`.
        unsafe { place_head(at.cast(), memory, Shared::<T>::last_placed) };
        Self { at: at.cast() }
    }

    /// The place `place` in memory `memory` keeps, a count of which it takes, for one held `T`
    /// not yet written: [`Self::placed`] at a place whose type is the value's own, so its
    /// alignment and its size are the held value's by construction.
    ///
    /// # Safety
    /// `place` is valid for writes of a `SharedPlace<T>`, and nothing else uses it while a count
    /// of `memory` is held; `memory` is live and its memory holds `place`.
    pub unsafe fn in_place(place: NonNull<SharedPlace<T>>, memory: NonNull<Kept>) -> Self {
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
        Shared { value }
    }
}

impl<T> Drop for SharedClaim<T> {
    fn drop(&mut self) {
        // SAFETY: the claim's head is written and its value never was: the memory `box_head`
        // allocated for `Shared::<T>::layout` (no memory named), or the count of the memory the
        // place lies in (`place_head`), is given back once, here, and nothing reaches it after.
        unsafe {
            match ptr::addr_of!((*self.at.as_ptr()).head.memory).read() {
                None => free_boxed(self.at.cast(), Shared::<T>::layout()),
                memory => give_back(memory),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::mem::MaybeUninit;

    /// Counts its drops in the cell it names.
    struct Counted<'a>(&'a Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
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
        assert!(core::ptr::eq(second.0, &drops));
        drop(second);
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
        let memory = Box::leak(Box::new(Kept::new(record_given_back)));
        let memory = NonNull::from(memory);
        let before = GIVEN_BACK.load(core::sync::atomic::Ordering::SeqCst);
        // SAFETY: the room is aligned for a `u64`, which is at least the `Held`'s alignment, holds
        // its bytes, and is used by nothing else while the value lives.
        let value =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), memory) };
        let held = value.clone();
        // SAFETY: the memory's own holder lets go first.
        unsafe { Kept::release(memory) };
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
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let first =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), memory) };
        let at = Shared::as_ptr(&first);
        // SAFETY: `at` is the value's place, whose room stands for the whole test.
        let reached = unsafe { Shared::<Counted<'_>>::retain_live(at) }.expect("a holder is left");
        assert!(Shared::ptr_eq(&first, &reached));
        assert!(
            core::ptr::eq(reached.0, &drops),
            "the value read where it lies"
        );
        // SAFETY: a holder is left, so the count's place is live.
        assert!(unsafe { Shared::kept(&first).as_ref() }.retain_live());
        // SAFETY: the count taken just above is handed over, once.
        let counted = unsafe { Shared::<Counted<'_>>::from_counted(at) };
        drop(first);
        drop(reached);
        assert_eq!(drops.get(), 0, "the counted holder is left");
        drop(counted);
        assert_eq!(drops.get(), 1, "dropped once, by the last");
        // SAFETY: the room still stands, though no holder is left.
        assert!(unsafe { Shared::<Counted<'_>>::retain_live(at) }.is_none());
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A value made from the place it is written at lies at the place it was handed. Turned red by
    /// a place handed to the maker other than the one the value is read at.
    #[test]
    fn a_value_made_from_its_place_lies_there() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let claim =
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), memory) };
        let handed = claim.value();
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { handed.as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above.
        let made = unsafe { claim.written() };
        assert_eq!(handed, Shared::as_ptr(&made), "made where it lies");
        drop(made);
        assert_eq!(drops.get(), 1);
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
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
        assert_eq!(boxed.0, 3);
        assert_eq!(Shared::as_ptr(&boxed).as_ptr() as usize % 32, 0);
        assert_eq!(
            Shared::kept(&boxed).as_ptr() as usize + core::mem::offset_of!(Held<Wide>, value),
            Shared::as_ptr(&boxed).as_ptr() as usize
        );
        assert_eq!(Shared::holders(&boxed), 1);
        let mut room = MaybeUninit::<[Wide; 4]>::uninit();
        assert!(Shared::<Wide>::layout().size() <= core::mem::size_of_val(&room));
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        // SAFETY: the room is aligned for a `Wide`, which is the `Held`'s alignment, holds its
        // bytes, and is used by nothing else while the value lives.
        let placed = unsafe { Shared::placed(NonNull::from(&mut room).cast(), Wide(5), memory) };
        assert_eq!(placed.0, 5);
        // SAFETY: the memory is live; the placed value holds a count of it beside its own.
        assert_eq!(unsafe { memory.as_ref() }.count.load(Ordering::Relaxed), 2);
        drop(placed);
        // SAFETY: as above.
        assert_eq!(unsafe { memory.as_ref() }.count.load(Ordering::Relaxed), 1);
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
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
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        // SAFETY: the room is aligned for a `WideDrop`, which is the `Held`'s alignment, holds
        // its bytes, and is used by nothing else while the value lives.
        let placed = unsafe { Shared::placed(start, WideDrop(&seen), memory) };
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
        assert_eq!(unsafe { memory.as_ref() }.count.load(Ordering::Relaxed), 1);
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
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
        assert_eq!(first.value, Shared::as_ptr(&first));
        assert!(core::ptr::eq(&*first, Shared::as_ptr(&first).as_ptr()));
        let kept = Shared::kept(&first);
        assert_eq!(
            kept.as_ptr() as usize + core::mem::offset_of!(Held<Wide>, value),
            Shared::as_ptr(&first).as_ptr() as usize
        );
        let second = first.clone();
        // SAFETY: a holder is left, so the count is live.
        assert_eq!(unsafe { kept.as_ref() }.count.load(Ordering::Relaxed), 2);
        drop(first);
        // SAFETY: as above.
        assert_eq!(unsafe { kept.as_ref() }.count.load(Ordering::Relaxed), 1);
        assert_eq!(second.0, 9, "the value is read where it lies");
    }

    /// A count taken past its bound is given straight back; one below it is kept, and a count
    /// given back while a holder is left leaves that holder's. Turned red by a `retain` that keeps
    /// a count past the bound (the count reads one more) or one that gives back a count below it
    /// (the control reads 1).
    #[test]
    fn a_count_past_its_bound_is_given_straight_back() {
        let kept = Kept::new(given_back_unseen);
        kept.retain();
        assert_eq!(
            kept.count.load(Ordering::Relaxed),
            2,
            "CONTROL: a count below the bound is taken"
        );
        // SAFETY: `kept` is live and holds two counts; one is given back, not the last.
        unsafe { Kept::release(NonNull::from(&kept)) };
        assert_eq!(kept.count.load(Ordering::Relaxed), 1, "a holder is left");
        kept.count.store(MOST_HOLDERS + 1, Ordering::Relaxed);
        kept.retain();
        assert_eq!(
            kept.count.load(Ordering::Relaxed),
            MOST_HOLDERS + 1,
            "the count past the bound was given back"
        );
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
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        let count = || {
            // SAFETY: the memory is live until the end of the test.
            unsafe { memory.as_ref() }.count.load(Ordering::Relaxed)
        };
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let claim =
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), memory) };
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
            unsafe { SharedClaim::<Counted<'_>>::placed(NonNull::from(&mut room).cast(), memory) };
        // SAFETY: the place the claim handed out, written whole once.
        unsafe { claim.value().as_ptr().write(Counted(&drops)) };
        // SAFETY: written whole just above.
        let held = unsafe { claim.written() };
        assert_eq!(count(), 2, "CONTROL: a written value keeps its count");
        drop(held);
        assert_eq!(drops.get(), 1, "CONTROL: dropped once, by its last holder");
        assert_eq!(count(), 1, "its last holder gives the count back");
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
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
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        let count = || {
            // SAFETY: the memory is live until the end of the test.
            unsafe { memory.as_ref() }.count.load(Ordering::Relaxed)
        };
        // SAFETY: a field of the owner, projected with no reference made, so not null.
        let place =
            unsafe { NonNull::new_unchecked(ptr::addr_of_mut!((*owner.as_mut_ptr()).place)) };
        // SAFETY: the field is the owner's, used by nothing else while the value lives, and the
        // memory's count is live until the end of the test.
        let claim = unsafe { SharedClaim::<Counted<'_>>::in_place(place, memory) };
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
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// What the memory's last count does where another test reads `GIVEN_BACK`: nothing.
    unsafe fn given_back_unseen(_kept: NonNull<Kept>) {}

    /// A reach by the value's place refused once no holder is left leaves the count at no holder:
    /// each refusal gives back nothing, so a later reach is refused too and nothing is dropped or
    /// given back twice. Turned red by a refused reach that makes a holder and lets go of it (the
    /// count wraps to its ceiling, and the next reach takes a holder of a dropped value).
    #[test]
    fn a_refused_reach_leaves_the_count_at_no_holder() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let value =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), memory) };
        let at = Shared::as_ptr(&value);
        // SAFETY: the room stands for the whole test, and the value's head lies in it.
        let count = || {
            unsafe { Shared::<Counted<'_>>::held_of(at).as_ref() }
                .head
                .kept
                .count
                .load(Ordering::Relaxed)
        };
        drop(value);
        assert_eq!(drops.get(), 1, "CONTROL: the last holder dropped it");
        for _ in 0..2 {
            // SAFETY: the room still stands, though no holder is left.
            assert!(unsafe { Shared::<Counted<'_>>::retain_live(at) }.is_none());
            assert_eq!(count(), 0, "the refusal gave nothing back");
        }
        assert_eq!(drops.get(), 1, "dropped once");
        // SAFETY: the memory's own holder lets go, its last.
        unsafe { Kept::release(memory) };
        // SAFETY: the count gave its place up; the box is taken back once, here.
        drop(unsafe { Box::from_raw(memory.as_ptr()) });
    }

    /// A weak holder of a placed value keeps a count of the memory the value lies in and none of
    /// the value: the value is dropped by its last holder, no holder is taken of it after, and the
    /// memory's last count is the weak holders'. Turned red by a weak holder that counts the value
    /// (the value outlives its holders) or not the memory (its count reaches zero first).
    #[test]
    fn a_weak_holder_keeps_a_placed_values_memory_and_not_the_value() {
        let drops = Cell::new(0);
        let mut room = MaybeUninit::<[u64; 16]>::uninit();
        let memory = NonNull::from(Box::leak(Box::new(Kept::new(given_back_unseen))));
        // SAFETY: the memory's count is leaked, so its place stands for the whole test.
        let count = || unsafe { memory.as_ref() }.count.load(Ordering::Relaxed);
        // SAFETY: as in `a_placed_value_keeps_its_memory_until_its_last_holder`.
        let value =
            unsafe { Shared::placed(NonNull::from(&mut room).cast(), Counted(&drops), memory) };
        // SAFETY: the memory's own holder lets go; the value holds a count of it.
        unsafe { Kept::release(memory) };
        assert_eq!(count(), 1, "CONTROL: the value's count of its memory");
        let weak = Shared::downgrade(&value);
        let other = weak.clone();
        assert_eq!(count(), 3, "each weak holder counts the memory");
        let held = weak.upgrade().expect("a holder is left");
        assert!(Shared::ptr_eq(&held, &value));
        drop(held);
        drop(value);
        assert_eq!(drops.get(), 1, "the last holder dropped the value");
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
