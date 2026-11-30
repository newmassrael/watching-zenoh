// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The engine's form: how its calls stand to its threads, chosen once here, and what that choice
//! decides of the locks the engine's state lies behind.
//!
//! A build with `threads` runs a read task beside the program's calls, so the session's state is
//! behind the host's or the kernel's lock and its rows count their calls on an atomic latch. A
//! build without it makes every call from one thread at a time: the state is behind a flag
//! (`one_thread_lock`) and the latches count with no read-modify-write. Everything that differs
//! between the two is a type of [`LockForm`], so a lock the engine adds (a face's, a link's send
//! half) is the form's lock and not a choice of its own; both forms are compiled in every build
//! and only [`CoopForm`] names the one in force.

mod one_thread_lock;

use core::ops::DerefMut;
use core::ptr::NonNull;

use wz_capi_port::os::{Mutex, MutexGuard};
use wz_runtime_coop::sync::{Confined, ConfinedOwner, LockKind};
use wz_session_core::row_callback::{OneThread, ThreadForm, Threads};

use one_thread_lock::{OneThreadGuard, OneThreadLock};

/// How the engine's calls stand to its threads: a read task may deliver beside the program's calls
/// (`threads`), or every call runs on the thread that steps the session.
#[cfg(feature = "threads")]
pub(crate) type CoopForm = Threads;
/// How the engine's calls stand to its threads: a read task may deliver beside the program's calls
/// (`threads`), or every call runs on the thread that steps the session.
#[cfg(not(feature = "threads"))]
pub(crate) type CoopForm = OneThread;

/// The latch each row of the engine's tables counts its calls on: [`CoopForm`]'s.
#[cfg(feature = "threads")]
pub(crate) type Latch = wz_session_core::row_callback::CallLatch;
/// The latch each row of the engine's tables counts its calls on: [`CoopForm`]'s.
#[cfg(not(feature = "threads"))]
pub(crate) type Latch = wz_session_core::row_callback::LocalLatch;

// The latch named above is the one the form names, so a row and the round agree on the form.
const _: fn(Latch) -> <CoopForm as ThreadForm>::Latch = |latch| latch;

/// The lock of a form: what keeps a value of the engine to one thread at a time, held through a
/// guard until it drops.
pub(crate) trait LockForm: ThreadForm {
    /// A value behind the lock.
    type Lock<T>;
    /// A hold of a [`Self::Lock`], let go as it drops.
    type Guard<'a, T: 'a>: DerefMut<Target = T>;

    /// A lock nobody holds made in `place`, around the value `make` writes in the place it is
    /// handed and lends back: a kernel's lock may point at itself, so it is made where it stays,
    /// and the value is written there and not in a frame on its way. A maker that lends back
    /// anything but the place it was handed has not written it there, and is refused with a panic.
    ///
    /// # Safety
    /// `place` is valid for writes of a [`Self::Lock`] and aligned for it, and what it held is
    /// overwritten without being dropped. The lock is not moved from `place` until it is dropped
    /// there (`drop_in_place`).
    // Its callers are the faces of the read that steps each face itself (`engine::direct`, a
    // build without the round) and the form's own tests; every other lock is made in two steps.
    #[cfg(any(not(wz_round), all(test, feature = "std")))]
    #[inline]
    unsafe fn init_at<T>(
        place: NonNull<Self::Lock<T>>,
        make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
    ) {
        // SAFETY: the caller's contract is `init_lock_at`'s, and the value's place it hands back is
        // written by `make` before anything reads it.
        unsafe {
            let field = Self::init_lock_at(place);
            let made: *const T = make(&mut *field.as_ptr().cast::<core::mem::MaybeUninit<T>>());
            assert!(
                core::ptr::eq(made, field.as_ptr()),
                "the value is written in the place it was handed"
            );
        }
    }

    /// `Self::init_at` in two steps: the lock, nobody holding it, made in `place` now, and the
    /// place of its value handed back for the caller to write there, so a value of many parts is
    /// written part by part where it stays and never whole in a frame on its way.
    ///
    /// # Safety
    /// As for `Self::init_at`; and the caller writes a whole `T` at the place handed back before
    /// the lock is taken, dropped, or reached by another thread.
    unsafe fn init_lock_at<T>(place: NonNull<Self::Lock<T>>) -> NonNull<T>;

    /// The value, held until the guard drops; a take while it is held waits until it is not.
    fn lock<'a, T: 'a>(lock: &'a Self::Lock<T>) -> Self::Guard<'a, T>;

    /// The value, held until the guard drops; `None`, without waiting, while it is held.
    fn try_lock<'a, T: 'a>(lock: &'a Self::Lock<T>) -> Option<Self::Guard<'a, T>>;

    /// The value, through the only reference there is.
    fn get_mut<T>(lock: &mut Self::Lock<T>) -> &mut T;

    /// How the session's runtime holds what it lends each link's session ([`SessionLock`]).
    type SessionLock: LockKind;
}

/// Other threads may call in: the host's lock, or the kernel's.
impl LockForm for Threads {
    type Lock<T> = Mutex<T>;
    type Guard<'a, T: 'a> = MutexGuard<'a, T>;
    // Several threads drive the session's faces: each value a link's session is lent has a lock of
    // its own, what the faces share is counted across threads, and a link's own handles are
    // counted for one task and move between threads with their face whole. A host lock is what
    // makes those locks; a build with none keeps every value under the session's one lock. The
    // terms are the build script's (`wz_value_locks`), which names the runtime's kind here, so a
    // script that says a lock per value where the runtime builds none does not compile.
    #[cfg(wz_value_locks)]
    type SessionLock = wz_runtime_coop::sync::ManyThreads;
    #[cfg(not(wz_value_locks))]
    type SessionLock = Confined<UnderCoreLock>;

    #[inline]
    unsafe fn init_lock_at<T>(place: NonNull<Mutex<T>>) -> NonNull<T> {
        // SAFETY: the caller's contract is `mutex_place_in`'s.
        unsafe { wz_capi_port::os::mutex_place_in(place) }
    }

    #[inline]
    fn lock<'a, T: 'a>(lock: &'a Mutex<T>) -> MutexGuard<'a, T> {
        lock.lock()
    }

    #[inline]
    fn try_lock<'a, T: 'a>(lock: &'a Mutex<T>) -> Option<MutexGuard<'a, T>> {
        lock.try_lock()
    }

    #[inline]
    fn get_mut<T>(lock: &mut Mutex<T>) -> &mut T {
        lock.get_mut()
    }
}

/// One thread at a time: a flag, as zenoh-pico's lock is nothing without its threads.
impl LockForm for OneThread {
    type Lock<T> = OneThreadLock<T>;
    type Guard<'a, T: 'a> = OneThreadGuard<'a, T>;
    type SessionLock = Confined<UnderCoreLock>;

    #[inline]
    unsafe fn init_lock_at<T>(place: NonNull<OneThreadLock<T>>) -> NonNull<T> {
        // SAFETY: the caller's contract is the lock's.
        unsafe { OneThreadLock::init_lock_at(place) }
    }

    #[inline]
    fn lock<'a, T: 'a>(lock: &'a OneThreadLock<T>) -> OneThreadGuard<'a, T> {
        lock.lock()
    }

    #[inline]
    fn try_lock<'a, T: 'a>(lock: &'a OneThreadLock<T>) -> Option<OneThreadGuard<'a, T>> {
        lock.try_lock()
    }

    #[inline]
    fn get_mut<T>(lock: &mut OneThreadLock<T>) -> &mut T {
        lock.get_mut()
    }
}

/// A value behind the lock of the engine's form.
pub(crate) type StateLock<T> = <CoopForm as LockForm>::Lock<T>;

/// A hold of a [`StateLock`].
pub(crate) type StateGuard<'a, T> = <CoopForm as LockForm>::Guard<'a, T>;

/// The owner of the values the session's runtime lends its links' sessions: the session's lock
/// (`CoreLock`), under which alone they are reached, so they take no lock of their own
/// ([`SessionLock`]).
pub(crate) enum UnderCoreLock {}

// SAFETY: the values a runtime of `Confined<UnderCoreLock>` lends are the state of the session's
// links (their actions, link states and kernels), all owned by the `Core` inside a `Confined` and
// reached by one thread at a time on the ground the engine's `Send` of `Confined` states: every
// path to them holds the session's `CoreLock` (the links' tasks run in `Core::run_tasks`, under
// `&mut Core`), the engine's drop reaches them with the lock's value owned (`CoreLock::dropping`),
// and no handle of them is handed out of the lock. The session's runtime is confined to the lock
// the same way (the open's `confine_tasks`): it and its local set are the `Core`'s, its tasks are
// spawned and run and their handles held by the `Core` alone, and the group's pace holds the set
// in an `Rc`.
unsafe impl ConfinedOwner for UnderCoreLock {}

/// The lock kind the form chooses ([`LockForm::SessionLock`]), made here once for the engine.
pub(crate) type FormLock = <CoopForm as LockForm>::SessionLock;

/// How the session's runtime holds what it lends a link's session: the form's lock kind, each part
/// of a link made of the tables the open lent and of nothing else: the open lends them before any
/// link opens.
#[cfg(not(wz_on_use))]
pub(crate) type SessionLock = wz_runtime_coop::sync::LinksLent<FormLock>;
/// The form's lock kind, each part of a link made on the heap as the link opens: a session whose
/// tables take their memory on use lends its links no table of cells.
#[cfg(wz_on_use)]
pub(crate) type SessionLock = wz_runtime_coop::sync::LinksOnHeap<FormLock>;

/// How the handles on the parts of one link are counted under [`SessionLock`]: the stacks the
/// engine opens its links over serve sessions counted so. Named by the crate's concrete kind
/// rather than as the lock kind's projection, so a bound that names it (`CoopLinks`) states one
/// trait: a supertrait over the projection is seen beside its normalized form, and a shorthand
/// such as `L::Pump` in a body is then ambiguous between the two.
pub(crate) use crate::LinkCount;

// The crate's kind is the one the form's lock kind counts a link's parts by, in every build.
const _: fn(
    core::marker::PhantomData<<SessionLock as LockKind>::LinkCount>,
) -> core::marker::PhantomData<LinkCount> = core::convert::identity;

/// How the handles on what the session's faces share are counted under [`SessionLock`]: the
/// session's entropy handle is counted so.
pub(crate) type SharedCount = <SessionLock as LockKind>::SharedCount;

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::{CoopForm, LockForm, UnderCoreLock};
    use core::marker::PhantomData;
    use wz_runtime_coop::sync::{Confined, LockKind};
    use wz_session_core::row_callback::{OneThread, ThreadForm, Threads};

    /// A take of `F`'s lock holds the value until its guard drops: a try meanwhile finds it
    /// held, one after takes it with what the hold wrote, and the value owned whole is that too.
    fn a_take_holds_until_its_guard_drops<F: LockForm>() {
        let mut place = core::mem::MaybeUninit::<F::Lock<u8>>::uninit();
        // SAFETY: the place is valid for writes of the lock, which stays there and is dropped
        // there below.
        unsafe {
            F::init_at(
                core::ptr::NonNull::from(&mut place).cast::<F::Lock<u8>>(),
                |value: &mut core::mem::MaybeUninit<u8>| value.write(1),
            )
        };
        // SAFETY: made above.
        let lock = unsafe { place.assume_init_mut() };
        let mut held = F::lock(lock);
        *held = 2;
        assert!(F::try_lock(lock).is_none(), "held, a try takes nothing");
        drop(held);
        assert_eq!(
            F::try_lock(lock).map(|value| *value),
            Some(2),
            "let go, a try takes what the hold wrote"
        );
        assert_eq!(
            *F::get_mut(lock),
            2,
            "owned whole, the value is the last written"
        );
        // SAFETY: made above, dropped once, where it was made.
        unsafe { place.assume_init_drop() };
    }

    /// Both forms' locks keep a value as a lock does. Turned red by a form whose guard does not
    /// let go as it drops, or whose try takes a held value.
    #[test]
    fn each_forms_lock_holds_its_value_until_the_guard_drops() {
        a_take_holds_until_its_guard_drops::<Threads>();
        a_take_holds_until_its_guard_drops::<OneThread>();
    }

    /// A lock of `F` made in two steps, its value written after at the place the lock handed back,
    /// holds it and lets go as one made with a maker, and the place lies inside the lock's bytes.
    fn a_lock_made_in_two_steps_holds_what_was_written<F: LockForm>() {
        let mut place = core::mem::MaybeUninit::<F::Lock<u16>>::uninit();
        let start = place.as_ptr() as usize;
        // SAFETY: the place is valid for writes of the lock, which stays there and is dropped
        // there below; the value is written at the place handed back before the lock is taken.
        let at = unsafe {
            let value =
                F::init_lock_at(core::ptr::NonNull::from(&mut place).cast::<F::Lock<u16>>());
            value.as_ptr().write(5);
            value.as_ptr() as usize
        };
        assert!(
            at >= start
                && at + core::mem::size_of::<u16>() <= start + core::mem::size_of::<F::Lock<u16>>(),
            "the value's place lies in the lock's place"
        );
        // SAFETY: made above, its value written.
        let lock = unsafe { place.assume_init_mut() };
        let held = F::lock(lock);
        assert!(F::try_lock(lock).is_none(), "held, a try takes nothing");
        drop(held);
        assert_eq!(F::try_lock(lock).map(|value| *value), Some(5));
        // SAFETY: made above, dropped once, where it was made.
        unsafe { place.assume_init_drop() };
    }

    /// Both forms' locks made in two steps hold what was written at the place they handed back.
    /// Turned red by a form whose lock hands back a place outside it, or is made held.
    #[test]
    fn each_forms_lock_made_in_two_steps_holds_what_was_written() {
        a_lock_made_in_two_steps_holds_what_was_written::<Threads>();
        a_lock_made_in_two_steps_holds_what_was_written::<OneThread>();
    }

    /// A stack that serves the sessions the form's lock counts, holding each link as the form holds
    /// one (`LinkHandles`), is a stack the engine opens its links over, whichever form is in force.
    /// Turned red by an engine bound that does not follow the link count of `SessionLock`.
    #[cfg(feature = "app-transport")]
    #[test]
    fn a_stack_of_the_session_locks_count_is_an_engines_stack() {
        fn opens_over<L: crate::CoopLinks>(_: PhantomData<L>) {}
        opens_over(PhantomData::<crate::app_link::AppLinks<super::LinkCount, crate::OwnedOpenSet>>);
    }

    /// Every form holds each link by one owner, its sink, whether the read steps the link in its
    /// face's row or the link runs as a task whose end owns it. Turned red by a form that counts
    /// the handles on a link again.
    #[test]
    fn every_form_holds_each_link_by_one_owner() {
        assert_eq!(
            core::any::TypeId::of::<crate::engine::LinkHandles>(),
            core::any::TypeId::of::<wz_runtime_coop::session_drive::OwnedHandles>()
        );
    }

    /// The form in force is the one the build's `threads` names: other threads call in exactly
    /// when it is on. Turned red by a choice of the form that does not follow the feature.
    #[test]
    fn the_form_in_force_follows_the_threads_feature() {
        assert_eq!(
            <CoopForm as ThreadForm>::OTHER_THREADS,
            cfg!(feature = "threads")
        );
    }

    /// The one-thread form lends a link's session its values under the session's one lock, with no
    /// lock of their own; the form of several threads gives each value its own lock, counts what
    /// the faces share across threads and a link's own handles for one task, where the build gives
    /// value locks (`wz_value_locks`), and keeps them under the session's lock as the one-thread
    /// form does where it does not. Turned red, at build, by a form whose `SessionLock` is
    /// another kind.
    #[test]
    fn each_form_lends_a_links_values_under_its_own_lock_kind() {
        fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}
        #[cfg(wz_value_locks)]
        same(
            PhantomData::<<Threads as LockForm>::SessionLock>,
            PhantomData::<wz_runtime_coop::sync::ManyThreads>,
        );
        #[cfg(wz_value_locks)]
        same(
            PhantomData::<<<Threads as LockForm>::SessionLock as LockKind>::LinkCount>,
            PhantomData::<wz_runtime_coop::link_cells::OneFace>,
        );
        #[cfg(wz_value_locks)]
        same(
            PhantomData::<<<Threads as LockForm>::SessionLock as LockKind>::SharedCount>,
            PhantomData::<wz_runtime_coop::link_cells::Atomic>,
        );
        #[cfg(not(wz_value_locks))]
        same(
            PhantomData::<<Threads as LockForm>::SessionLock>,
            PhantomData::<Confined<UnderCoreLock>>,
        );
        same(
            PhantomData::<<super::SessionLock as LockKind>::LinkCount>,
            PhantomData::<crate::LinkCount>,
        );
        same(
            PhantomData::<<OneThread as LockForm>::SessionLock>,
            PhantomData::<Confined<UnderCoreLock>>,
        );
    }
}
