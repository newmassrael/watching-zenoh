// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The engine's form: how its calls stand to its threads, chosen once here, and what that choice
//! decides of the locks the engine's state lies behind.
//!
//! A build with `threads` runs a read task beside the program's calls, so the session's state is
//! behind the host's or the kernel's lock and its rows count their calls on an atomic latch. A
//! build without it makes every call from one thread at a time: the state is behind a flag
//! (`wz_host_sync::Flag`, under the one typed lock `wz_host_sync::in_place::Mutex`) and the latches
//! count with no read-modify-write. Everything that differs
//! between the two is a type of [`LockForm`], so a lock the engine adds (a face's, a link's send
//! half) is the form's lock and not a choice of its own; both forms are compiled in every build
//! and only [`CoopForm`] names the one in force.

use core::ops::Deref;
use core::ops::DerefMut;
use core::ptr::NonNull;

use wz_host_sync::{in_place, Flag};
use wz_platform::os::{Mutex, MutexGuard};
use wz_runtime_coop::sync::{Confined, ConfinedOwner, HoldRank, LockKind, RankHeld};
use wz_session_core::row_callback::{OneThread, ThreadForm, Threads};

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

// The latch named above is the one the form names, so a row and the session core's calls agree on
// the form.
const _: fn(Latch) -> <CoopForm as ThreadForm>::Latch = |latch| latch;

/// The lock of a form: what keeps a value of the engine to one thread at a time, held through a
/// guard until it drops.
pub(crate) trait LockForm: ThreadForm {
    /// A value behind the lock.
    type Lock<T>;
    /// A hold of a [`Self::Lock`], let go as it drops.
    type Guard<'a, T: 'a>: DerefMut<Target = T>;

    /// The lock, nobody holding it, made in `place` now, and the place of its value handed back for
    /// the caller to write there: a kernel's lock may point at itself, so it is made where it stays,
    /// and a value of many parts is written part by part where it stays and never whole in a frame
    /// on its way.
    ///
    /// # Safety
    /// `place` is valid for writes of a [`Self::Lock`] and aligned for it, and what it held is
    /// overwritten without being dropped. The lock is not moved from `place` until it is dropped
    /// there (`drop_in_place`). The caller writes a whole `T` at the place handed back before the
    /// lock is taken, dropped, or reached by another thread.
    unsafe fn init_lock_at<T>(place: NonNull<Self::Lock<T>>) -> NonNull<T>;

    /// The value, held until the guard drops; a take while it is held waits until it is not.
    #[cfg(any(
        wz_leaders,
        test,
        debug_assertions,
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    // Its callers are the faces' slots (`engine::direct`), the declaration watches' table
    // (`engine::decl_watch`) and the form's own tests: the session's
    // lock is taken through its own type (`engine::SessionMutex`), the monitor's where threads
    // take it.
    fn lock<'a, T: 'a>(lock: &'a Self::Lock<T>) -> Self::Guard<'a, T>;

    /// The value, held until the guard drops; `None`, without waiting, while it is held.
    #[cfg(any(wz_leaders, test, debug_assertions))]
    // Its callers are those of `Self::lock`.
    fn try_lock<'a, T: 'a>(lock: &'a Self::Lock<T>) -> Option<Self::Guard<'a, T>>;

    /// The value, through the only reference there is.
    fn get_mut<T>(lock: &mut Self::Lock<T>) -> &mut T;

    /// Where the value lies, the lock not taken ([`lend_guarded`]).
    #[cfg(not(any(test, debug_assertions)))]
    fn data_ptr<T>(lock: &Self::Lock<T>) -> *mut T;

    /// How the session's runtime holds what it lends each link's session ([`SessionLock`]).
    type SessionLock: LockKind;
}

/// Other threads may call in: the host's lock, or the kernel's.
impl LockForm for Threads {
    type Lock<T> = Mutex<T>;
    type Guard<'a, T: 'a> = MutexGuard<'a, T>;
    // Several threads drive the session's faces: each value a link's session is lent is reached
    // under one of the face's locks (`UnderFaceLocks`), what the faces share is counted across
    // threads, and a link's own handles are counted for one task and move between threads with
    // their face whole. A host's lock is what makes the face's locks: a target with none, or a
    // build whose environment withholds them (`wz_one_lock`, the build script's), keeps every
    // value under the session's one lock. The terms are the runtime's (`HeldByThreads`), so a form that says the
    // face's locks where the runtime builds none does not compile.
    #[cfg(all(
        not(wz_one_lock),
        any(unix, windows),
        target_has_atomic = "8",
        target_has_atomic = "64"
    ))]
    type SessionLock = Confined<UnderFaceLocks>;
    #[cfg(not(all(
        not(wz_one_lock),
        any(unix, windows),
        target_has_atomic = "8",
        target_has_atomic = "64"
    )))]
    type SessionLock = Confined<UnderCoreLock>;

    #[inline]
    unsafe fn init_lock_at<T>(place: NonNull<Mutex<T>>) -> NonNull<T> {
        // SAFETY: the caller's contract is `mutex_place_in`'s.
        unsafe { wz_platform::os::mutex_place_in(place) }
    }

    #[cfg(any(
        wz_leaders,
        test,
        debug_assertions,
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    #[inline]
    fn lock<'a, T: 'a>(lock: &'a Mutex<T>) -> MutexGuard<'a, T> {
        #[cfg(not(wz_owners))]
        {
            lock.lock()
        }
        // A slot handed over keeps the tell an owner left meanwhile (`engine::direct`'s `SlotHold`),
        // which this take is handed: left again to its own hold, whose let go carries it out.
        #[cfg(wz_owners)]
        {
            let (held, notes) = lock.lock_noted();
            if notes != 0 {
                let _held = lock.leave_held(notes);
            }
            held
        }
    }

    #[cfg(any(wz_leaders, test, debug_assertions))]
    #[inline]
    fn try_lock<'a, T: 'a>(lock: &'a Mutex<T>) -> Option<MutexGuard<'a, T>> {
        lock.try_lock()
    }

    #[inline]
    fn get_mut<T>(lock: &mut Mutex<T>) -> &mut T {
        lock.get_mut()
    }

    #[cfg(not(any(test, debug_assertions)))]
    #[inline]
    fn data_ptr<T>(lock: &Mutex<T>) -> *mut T {
        lock.data_ptr()
    }
}

/// One thread at a time: a flag, as zenoh-pico's lock is nothing without its threads.
impl LockForm for OneThread {
    type Lock<T> = in_place::Mutex<T, Flag>;
    type Guard<'a, T: 'a> = in_place::MutexGuard<'a, T, Flag>;
    type SessionLock = Confined<UnderCoreLock>;

    #[inline]
    unsafe fn init_lock_at<T>(place: NonNull<in_place::Mutex<T, Flag>>) -> NonNull<T> {
        // SAFETY: the caller's contract is the lock's.
        unsafe { in_place::Mutex::init_lock_at(place) }
    }

    #[cfg(any(
        wz_leaders,
        test,
        debug_assertions,
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    #[inline]
    fn lock<'a, T: 'a>(lock: &'a in_place::Mutex<T, Flag>) -> in_place::MutexGuard<'a, T, Flag> {
        lock.lock()
    }

    #[cfg(any(wz_leaders, test, debug_assertions))]
    #[inline]
    fn try_lock<'a, T: 'a>(
        lock: &'a in_place::Mutex<T, Flag>,
    ) -> Option<in_place::MutexGuard<'a, T, Flag>> {
        lock.try_lock()
    }

    #[inline]
    fn get_mut<T>(lock: &mut in_place::Mutex<T, Flag>) -> &mut T {
        lock.get_mut()
    }

    #[cfg(not(any(test, debug_assertions)))]
    #[inline]
    fn data_ptr<T>(lock: &in_place::Mutex<T, Flag>) -> *mut T {
        lock.data_ptr()
    }
}

/// A value behind the lock of the engine's form.
pub(crate) type StateLock<T> = <CoopForm as LockForm>::Lock<T>;

/// A hold of a [`StateLock`]. A build of threads whose one reader lends each slot under its seat
/// holds none in its release form.
#[cfg(any(
    not(feature = "threads"),
    wz_leaders,
    test,
    debug_assertions,
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
pub(crate) type StateGuard<'a, T> = <CoopForm as LockForm>::Guard<'a, T>;

/// Fail a debug build that is to wait for a lock of the form at `rank` under one of a later rank
/// ([`RankHeld::check_wait`]), where other threads call in.
#[cfg(feature = "threads")]
#[inline]
pub(crate) fn check_wait(rank: HoldRank) {
    if <CoopForm as ThreadForm>::OTHER_THREADS {
        RankHeld::check_wait(rank);
    }
}

/// The mark of a take of `lock`, a lock of the form at `rank` ([`HoldRank`]), that waits for its
/// holder: checked before the wait and kept where other threads call in, whose takes wait; nothing
/// where one thread makes every call, whose takes never wait.
#[inline]
pub(crate) fn rank_waited<T: ?Sized>(rank: HoldRank, lock: &T) -> RankHeld {
    if <CoopForm as ThreadForm>::OTHER_THREADS {
        RankHeld::waited(rank, lock)
    } else {
        RankHeld::none()
    }
}

/// The mark of a take of `lock`, a lock of the form at `rank`, that waited for nothing, as
/// [`rank_waited`] marks one that waits, checked against nothing.
#[inline]
pub(crate) fn rank_tried<T: ?Sized>(rank: HoldRank, lock: &T) -> RankHeld {
    if <CoopForm as ThreadForm>::OTHER_THREADS {
        RankHeld::tried(rank, lock)
    } else {
        RankHeld::none()
    }
}

/// The mark of a lend of `cell`, whose lock of the form at `rank` is not taken
/// ([`RankHeld::lent`]), kept where [`rank_tried`] keeps one.
#[inline]
pub(crate) fn rank_lent<T: ?Sized>(rank: HoldRank, cell: &T) -> RankHeld {
    if <CoopForm as ThreadForm>::OTHER_THREADS {
        RankHeld::lent(rank, cell)
    } else {
        RankHeld::none()
    }
}

/// A hold of a [`StateLock`] at its rank in the order a session's locks are taken in
/// ([`HoldRank`]), marked on the thread from its take to its drop, so a wait made under it on a
/// lock of an earlier rank fails a debug build at once.
// Its callers are the faces of the read that steps each face itself (`engine::direct`) and the
// form's own tests.
pub(crate) struct RankedGuard<G> {
    guard: G,
    /// Dropped after the guard, once the lock is let go of.
    _rank: RankHeld,
}

#[cfg(wz_owners)]
impl<G> RankedGuard<G> {
    /// The mark of the hold, whose guard is forgotten: the lock stays held, its holder's to let go of.
    #[inline(always)]
    pub(crate) fn keep(self) -> RankHeld {
        core::mem::forget(self.guard);
        self._rank
    }
}

#[cfg(all(feature = "group", not(wz_owners)))]
impl<G> RankedGuard<G> {
    /// End the hold here: the lock is let go of, or, where the value is lent under the caller's own
    /// guard, the lend is over, which takes nothing.
    #[inline(always)]
    pub(crate) fn end(self) {}
}

impl<G: Deref> Deref for RankedGuard<G> {
    type Target = G::Target;

    #[inline]
    fn deref(&self) -> &G::Target {
        &self.guard
    }
}

impl<G: DerefMut> DerefMut for RankedGuard<G> {
    #[inline]
    fn deref_mut(&mut self) -> &mut G::Target {
        &mut self.guard
    }
}

/// The value of `lock`, a lock of `rank`, held until the guard drops, waiting while another
/// holds it: a debug build fails before the wait where the calling thread holds a lock of a later
/// rank ([`rank_waited`]).
#[cfg(any(wz_leaders, test, debug_assertions))]
#[inline]
pub(crate) fn lock_ranked<'a, T: 'a>(
    lock: &'a StateLock<T>,
    rank: HoldRank,
) -> RankedGuard<StateGuard<'a, T>> {
    let rank = rank_waited(rank, lock);
    RankedGuard {
        guard: <CoopForm as LockForm>::lock(lock),
        _rank: rank,
    }
}

/// The value of `lock`, a lock of `rank`, held until the guard drops; `None`, without waiting,
/// while another holds it. Compiled with a face's try of its read slot and the tests of the locks.
#[cfg(any(
    wz_leaders,
    all(
        test,
        feature = "std",
        any(
            all(feature = "group", feature = "app-transport"),
            all(feature = "listen", feature = "reassembly-router"),
            all(feature = "threads", debug_assertions)
        )
    )
))]
#[inline]
pub(crate) fn try_lock_ranked<'a, T: 'a>(
    lock: &'a StateLock<T>,
    rank: HoldRank,
) -> Option<RankedGuard<StateGuard<'a, T>>> {
    let guard = <CoopForm as LockForm>::try_lock(lock)?;
    Some(RankedGuard {
        guard,
        _rank: rank_tried(rank, lock),
    })
}

/// The value of a [`StateLock`] as [`lend_guarded`] lends it: nothing but the value, and in a debug
/// build the hold of the lock that checks no other holder reaches it meanwhile.
#[cfg(any(test, debug_assertions))]
pub(crate) type LentGuarded<'a, T> = RankedGuard<StateGuard<'a, T>>;
/// The value of a [`StateLock`] as [`lend_guarded`] lends it.
#[cfg(not(any(test, debug_assertions)))]
pub(crate) type LentGuarded<'a, T> = RankedGuard<&'a mut T>;

/// The value of `lock`, lent with no take of the lock to a caller whose own guard keeps every
/// other holder out. A debug build tries the lock and fails where another holds it; the hold is
/// marked as a lend ([`rank_lent`]), so the lockset check asks the caller's own guard of every take.
///
/// # Safety
/// No other hold or lend of the value lives while this one does, and each before and after it is
/// ordered with it by the caller's guard.
#[inline(always)]
pub(crate) unsafe fn lend_guarded<'a, T: 'a>(
    lock: &'a StateLock<T>,
    rank: HoldRank,
) -> LentGuarded<'a, T> {
    #[cfg(any(test, debug_assertions))]
    {
        let held = <CoopForm as LockForm>::try_lock(lock);
        debug_assert!(
            held.is_some(),
            "a value lent under its caller's guard has another holder: {rank:?}"
        );
        RankedGuard {
            // A test built without debug assertions waits for the holder instead of failing.
            guard: held.unwrap_or_else(|| <CoopForm as LockForm>::lock(lock)),
            _rank: rank_lent(rank, lock),
        }
    }
    #[cfg(not(any(test, debug_assertions)))]
    RankedGuard {
        // SAFETY: the caller's contract: the value has no other holder while this lend lives.
        guard: unsafe { &mut *<CoopForm as LockForm>::data_ptr(lock) },
        _rank: rank_lent(rank, lock),
    }
}

/// A lock of the form in force made in a place of its own on the heap, where it stays until it is
/// dropped there: what a test of the order of a session's locks takes in place of a face's slot.
#[cfg(all(test, feature = "std", feature = "threads", debug_assertions))]
pub(crate) struct PlacedLock<T>(alloc::boxed::Box<core::mem::MaybeUninit<StateLock<T>>>);

#[cfg(all(test, feature = "std", feature = "threads", debug_assertions))]
impl<T> PlacedLock<T> {
    /// A lock nobody holds around `value`.
    pub(crate) fn new(value: T) -> Self {
        let mut place = alloc::boxed::Box::new(core::mem::MaybeUninit::<StateLock<T>>::uninit());
        // SAFETY: the box's place is valid for writes of the lock and aligned for it, and the box
        // keeps it where it is until the drop below drops it there.
        unsafe {
            <CoopForm as LockForm>::init_lock_at(NonNull::from(&mut *place).cast::<StateLock<T>>())
                .write(value);
        }
        Self(place)
    }
}

#[cfg(all(test, feature = "std", feature = "threads", debug_assertions))]
impl<T> Deref for PlacedLock<T> {
    type Target = StateLock<T>;

    fn deref(&self) -> &StateLock<T> {
        // SAFETY: made by `Self::new`, and dropped only by `Self`'s drop.
        unsafe { self.0.assume_init_ref() }
    }
}

#[cfg(all(test, feature = "std", feature = "threads", debug_assertions))]
impl<T> Drop for PlacedLock<T> {
    fn drop(&mut self) {
        // SAFETY: made by `Self::new`, dropped here once, where it was made.
        unsafe { self.0.assume_init_drop() }
    }
}

/// The flag of a face's place one holder at a time takes: one that keeps the change asked inside a
/// hold for the holder to make, where one can be (`wz_place_carries`).
#[cfg(wz_place_carries)]
pub(crate) type OneHolderPlace = Flag;

/// The flag of a face's place one holder at a time takes, no change of which is asked inside a
/// hold: in the one-lock form both lie under the session's lock, and on one thread a hold runs no
/// code of the program's.
#[cfg(not(wz_place_carries))]
pub(crate) type OneHolderPlace = wz_runtime_coop::sync::UnnestedFlag;

/// The owner of the values the session's runtime lends its links' sessions: the session's lock
/// (`Session::lock`), under which alone they are reached, so they take no lock of their own
/// ([`SessionLock`]).
pub(crate) enum UnderCoreLock {}

// SAFETY: the values a runtime of `Confined<UnderCoreLock>` lends are the state of the session's
// links (their actions, link states and kernels), all owned by the engine's state inside a `Confined` and
// reached by one thread at a time on the ground the engine's `Send` of `Confined` states: every
// path to them holds the session's lock (`Session::lock`) (the read steps each link under it, in one thread
// and in the one-lock form, `wz_one_lock`, and lets it go only while a record is handed out, with
// no link's value reached), the engine's drop reaches them with the lock's value owned
// (`Session::dropping`), and no handle of them is handed out of the lock. Their words alone are
// read with the lock not held, by a read that works out its wait (a link's due, the bound over the
// links' dues): where a read task runs beside the program's calls they are the target's atomic word
// (`HeldUnderOneLock`), written under the lock and loaded from any thread, and without one the
// read is the program's one thread. The session's runtime is reached under the lock the same way (the runtime's `single-context`, which a host build
// selects): it and its local set are the engine's state's.
unsafe impl ConfinedOwner for UnderCoreLock {
    // Where one thread runs the dial role's one link, nothing runs beside a send, and where every
    // send ends in its call (`wz_in_place`) none holds what the read needs: the link waits for its
    // room in place, within the message's deadline, as zenoh-pico's send waits in its socket's
    // write (`Session::on_dial`).
    const LINKS_WAIT_FOR_ROOM: bool = cfg!(wz_links_wait);
    const SENDS_END_IN_CALL: bool = cfg!(wz_in_place);
    // A build that tells each change as it is made hands its links no two at once.
    const KEYS_GO_BESIDE: bool = cfg!(not(wz_told_at_once));
    // Every place of such a runtime is reached under the session's lock too, so its lock is the
    // flag of one holder at a time.
    type PlaceLock = OneHolderPlace;
    // Where a read task waits beside the program's calls, it reads the links' dues and the
    // session's own with nothing held: those words are the target's atomic word, every other
    // value a cell under the lock. Without it one thread makes every read.
    #[cfg(feature = "threads")]
    type Holders = wz_runtime_coop::sync::HeldUnderOneLock;
    #[cfg(not(feature = "threads"))]
    type Holders = wz_runtime_coop::sync::HeldByOneTask;
}

/// The owner of the values the session's runtime lends its links' sessions where a read task
/// steps each face beside the program's calls: each value is reached under one lock of the face's
/// or the session's (the reader's seat, the face's send place, the session's lock), the same one
/// at every take, so it takes no lock of its own.
#[cfg(all(
    not(wz_one_lock),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
pub(crate) enum UnderFaceLocks {}

// SAFETY: each value a runtime of `Confined<UnderFaceLocks>` lends has one holder, the lock every
// path to it holds (the table of `docs/design/one-lock.md` 4.3.1); a debug build on `std`
// fails the take of a value made by a second thread under no lock every take of it held
// (`wz_runtime_coop::sync::OwnerHeld`), over every suite of this crate.
#[cfg(all(
    not(wz_one_lock),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
unsafe impl ConfinedOwner for UnderFaceLocks {
    // A send on a face is made by whichever thread holds the face's place, beside the session's
    // lock: the place's lock is the host's.
    type PlaceLock = wz_host_sync::HostLock;
    type Holders = wz_runtime_coop::sync::HeldByThreads;
    // A send waits for its link's room in place where every send ends in its call: the read steps
    // the link by its read slot, which no send holds.
    const LINKS_WAIT_FOR_ROOM: bool = cfg!(wz_links_wait);
    const SENDS_END_IN_CALL: bool = cfg!(wz_in_place);
    // A build that tells each change as it is made hands its links no two at once.
    const KEYS_GO_BESIDE: bool = cfg!(not(wz_told_at_once));
}

/// The lock kind the form chooses ([`LockForm::SessionLock`]), made here once for the engine.
pub(crate) type FormLock = <CoopForm as LockForm>::SessionLock;

/// The form's lock kind, each part of a link made of the tables the open lent and of nothing else:
/// the open lends them before any link opens.
type TablesLock = wz_runtime_coop::sync::LinksLent<FormLock>;

/// How the session's runtime holds what it lends a link's session: the form's lock kind, each part
/// of a link where the tables' policy puts it (`TablesLock`).
#[cfg(not(wz_link_pipeline))]
pub(crate) type SessionLock = TablesLock;
/// The form's lock kind, each part of a link where the tables' policy puts it (`TablesLock`) but
/// its buffers, which are its pipeline's, of the heap (`build.rs`, `LinkSupply::Pipeline`).
#[cfg(wz_link_pipeline)]
pub(crate) type SessionLock = wz_runtime_coop::sync::LinksPiped<TablesLock>;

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
            F::init_lock_at(core::ptr::NonNull::from(&mut place).cast::<F::Lock<u8>>()).write(1);
        }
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

    /// A value lent under its caller's own guard is reached and written, and the lock is free again
    /// once the lend ends; one lent beside a holder fails at once. Turned red by a lend that waits
    /// for the holder, that reaches the value beside it or that does not say where it lies
    /// (`super::lend_guarded`).
    #[cfg(all(feature = "threads", feature = "std", debug_assertions))]
    #[test]
    fn a_value_is_lent_under_its_callers_guard_and_never_beside_a_holder() {
        use super::{lend_guarded, try_lock_ranked, PlacedLock};
        use std::panic::{catch_unwind, AssertUnwindSafe};
        use wz_runtime_coop::sync::{HoldRank, RankHeld};
        let slot = PlacedLock::new(0_u32);
        {
            // SAFETY: this thread alone reaches the lock, which no hold or lend is made of
            // meanwhile.
            let mut lent = unsafe { lend_guarded(&slot, HoldRank::ReadSlot) };
            *lent = 7;
            let mut held = std::vec::Vec::new();
            let named = RankHeld::each_lock_held(|at| held.push(at));
            let at = core::ptr::from_ref(&*slot) as usize;
            assert_eq!((named, held), (true, std::vec![at]), "whose the lend is");
        }
        let held = try_lock_ranked(&slot, HoldRank::ReadSlot).expect("the lend is over");
        assert_eq!(*held, 7, "what the lend wrote");
        let beside = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the lend fails before it reaches the value, which is what is asked.
            let _ = unsafe { lend_guarded(&slot, HoldRank::ReadSlot) };
        }));
        assert!(beside.is_err(), "a lend beside a holder");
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

    /// A stack that serves the sessions the form's lock counts, holding each link by one owner, is a
    /// stack the engine opens its links over, whichever form is in force.
    /// Turned red by an engine bound that does not follow the link count of `SessionLock`.
    #[cfg(feature = "app-transport")]
    #[test]
    fn a_stack_of_the_session_locks_count_is_an_engines_stack() {
        fn opens_over<L: crate::CoopLinks>(_: PhantomData<L>) {}
        opens_over(
            PhantomData::<
                crate::app_link::AppLinks<
                    super::LinkCount,
                    crate::app_link::AppSockets,
                    wz_runtime_posix::host::Entropy,
                >,
            >,
        );
    }

    /// The read slot's column across two threads: a read holds its face's slot and waits for the
    /// session's lock, which a call holds; the call tries the slot and finds it held, and its wait
    /// on the slot fails at once rather than closing the cycle, after which the read takes the
    /// lock. Turned red by a take of a slot that is not checked against the later ranks
    /// (`super::lock_ranked`), which leaves the two threads waiting on each other, or by a try
    /// under them that fails.
    #[cfg(all(feature = "threads", feature = "std", debug_assertions))]
    #[test]
    fn a_call_holding_the_session_fails_its_wait_on_a_slot_a_read_holds() {
        use super::{lock_ranked, try_lock_ranked, PlacedLock, StateLock};
        use std::panic::{catch_unwind, AssertUnwindSafe};
        use std::sync::mpsc;
        use wz_runtime_coop::sync::HoldRank;
        let slot = PlacedLock::new(0_u32);
        let session = PlacedLock::new(0_u32);
        let slot_lock: &StateLock<u32> = &slot;
        let session_lock: &StateLock<u32> = &session;
        let (session_held, call_holds) = mpsc::channel();
        let (slot_held, read_holds) = mpsc::channel();
        std::thread::scope(|scope| {
            let read = scope.spawn(move || {
                call_holds.recv().expect("the call holds the session");
                let mut held = lock_ranked(slot_lock, HoldRank::ReadSlot);
                slot_held.send(()).expect("the call waits for the read");
                let state = lock_ranked(session_lock, HoldRank::Session);
                *held = *state;
                *held
            });
            let mut state = lock_ranked(session_lock, HoldRank::Session);
            session_held.send(()).expect("the read waits for the call");
            read_holds.recv().expect("the read holds its slot");
            assert!(
                try_lock_ranked(slot_lock, HoldRank::ReadSlot).is_none(),
                "the read holds the slot"
            );
            let waited = catch_unwind(AssertUnwindSafe(|| {
                drop(lock_ranked(slot_lock, HoldRank::ReadSlot));
            }));
            assert!(
                waited.is_err(),
                "a wait on the slot under the session fails before it waits"
            );
            *state = 6;
            drop(state);
            assert_eq!(
                read.join().expect("the read ends"),
                6,
                "the read took the session once the call let it go"
            );
        });
        assert!(
            try_lock_ranked(slot_lock, HoldRank::ReadSlot).is_some(),
            "the read let its slot go"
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

    /// A face's place of one holder at a time keeps a change for its holder only on one thread over
    /// the program's own transport, whose calls run inside a hold, and keeps no word elsewhere; the
    /// place of the one thread's faces is that place. Turned red by a `wz_place_carries` given
    /// otherwise, which loses a close asked inside a send or pays for one that cannot be.
    #[test]
    fn a_one_holder_place_keeps_a_change_only_where_one_is_asked_inside_a_hold() {
        assert_eq!(
            <super::OneHolderPlace as wz_host_sync::NotedRawMutex>::KEEPS,
            cfg!(all(feature = "app-transport", not(feature = "threads")))
        );
    }

    /// The one-thread form lends a link's session its values under the session's one lock, with no
    /// lock of their own; the form of several threads lends them under the face's locks, with no
    /// lock of their own either, counts what the faces share across threads and a link's own
    /// handles for one task, where the target gives the face's locks and the environment does not
    /// withhold them, and keeps them under the session's lock as the one-thread form does in the
    /// one-lock form (`wz_one_lock`). Turned red, at build, by a form whose `SessionLock` is
    /// another kind, whose holders are one task's where
    /// threads drive the faces, or whose values of a lock of their own (`LockKind::OwnLock`) keep one
    /// in a form where one lock keeps every value, or none where threads drive the faces, or
    /// whose transmit conduit keeps a lock of its own where threads drive the faces.
    #[test]
    fn each_form_lends_a_links_values_under_its_own_lock_kind() {
        fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}
        // Where threads drive the faces: each value under the face's locks, the place the host's
        // lock, a value of a lock of its own the host's, the faces' shares counted across threads
        // and a link's own handles for one task.
        #[cfg(all(
            not(wz_one_lock),
            any(unix, windows),
            target_has_atomic = "8",
            target_has_atomic = "64"
        ))]
        {
            type Kind = <Threads as LockForm>::SessionLock;
            same(
                PhantomData::<Kind>,
                PhantomData::<Confined<super::UnderFaceLocks>>,
            );
            same(
                PhantomData::<<Kind as LockKind>::PlaceLock>,
                PhantomData::<wz_host_sync::HostLock>,
            );
            same(
                PhantomData::<<Kind as LockKind>::OwnLock<u32>>,
                PhantomData::<wz_host_sync::in_place::Mutex<u32>>,
            );
            // A transmit conduit is a value lent with no lock of its own (the runtime's `Mutex`,
            // `transport_tx.rs` `type HeldConduit`): the face's place every writer of it holds
            // keeps it, in the form whose faces have places and in the send lock's alike.
            same(
                PhantomData::<<Kind as LockKind>::Mutex<wz_session_core::transport_tx::BatchTx>>,
                PhantomData::<
                    wz_runtime_coop::sync::OwnerHeld<
                        wz_session_core::transport_tx::BatchTx,
                        super::UnderFaceLocks,
                    >,
                >,
            );
            same(
                PhantomData::<<Kind as LockKind>::LinkCount>,
                PhantomData::<wz_runtime_coop::link_cells::OneFace>,
            );
            same(
                PhantomData::<<Kind as LockKind>::SharedCount>,
                PhantomData::<wz_runtime_coop::link_cells::Atomic>,
            );
        }
        // Where one lock keeps every value: one of a lock of its own is held as every other, with
        // no lock, no flag and no steps of its own.
        #[cfg(not(all(
            not(wz_one_lock),
            any(unix, windows),
            target_has_atomic = "8",
            target_has_atomic = "64"
        )))]
        {
            type Kind = <Threads as LockForm>::SessionLock;
            same(PhantomData::<Kind>, PhantomData::<Confined<UnderCoreLock>>);
            same(
                PhantomData::<<Kind as LockKind>::OwnLock<u32>>,
                PhantomData::<wz_runtime_coop::sync::OwnerHeld<u32, UnderCoreLock>>,
            );
            // A face's place is the flag the session's lock keeps, and a link's handles are
            // counted for one task, as no other thread reaches them but under that lock.
            same(
                PhantomData::<<Kind as LockKind>::PlaceLock>,
                PhantomData::<super::OneHolderPlace>,
            );
            same(
                PhantomData::<<Kind as LockKind>::LinkCount>,
                PhantomData::<wz_runtime_coop::link_cells::OneTask>,
            );
        }
        same(
            PhantomData::<<<OneThread as LockForm>::SessionLock as LockKind>::OwnLock<u32>>,
            PhantomData::<wz_runtime_coop::sync::OwnerHeld<u32, UnderCoreLock>>,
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
