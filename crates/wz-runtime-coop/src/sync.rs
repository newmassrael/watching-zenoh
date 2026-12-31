// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Per-runtime synchronization primitive aliases for the lwIP / MCU
//! profile (R311au scope C).
//!
//! R311w decision lock (per §5.P caveat) selected **option (a) —
//! per-runtime type alias** over option (b) a `MutexFamily` GAT (HKT
//! ergonomics) and option (c) AP/MCU source-tree fork (single-source-
//! tree violation). The tokio profile binds through
//! `wz_runtime_tokio::sync` (`std::sync::Mutex<T>` /
//! `std::sync::RwLock<T>`); this module is the matching MCU-profile
//! binding so future cross-runtime code reading `use
//! wz_runtime_coop::sync::Mutex` lands on a real per-arch primitive.
//!
//! ## Why `critical_section::Mutex<RefCell<T>>`
//!
//! The MCU profile assumes a single-core, interrupt-driven execution
//! model (lwIP's `tcpip_thread` running cooperatively with hardware
//! ISRs). `critical_section::Mutex<T>` acquires its lock by disabling
//! interrupts in a critical section, which is the canonical
//! single-core IRQ-safe primitive for this environment:
//!
//! **Send + Sync**: `critical_section::Mutex<T>: Send + Sync where T:
//! Send`. The trait-level `Runtime::Mutex` bound (`Send + Sync +
//! 'static where T: Send + 'static`) is satisfied via the `RefCell<T>`
//! interior — `RefCell<T>: Send where T: Send`, and the outer
//! `critical_section::Mutex` adds the `Sync` half by interrupt-
//! disabling lock acquisition. The `T: Send + 'static` trait bound
//! propagates to `T: Send + 'static` for the inner value, matching
//! tokio's `std::sync::Mutex<T>: Sync where T: Send` shape one-to-one.
//!
//! **No allocator dep**: the `RefCell<T>` interior keeps the primitive
//! `#![no_std]`-compatible without `alloc`. Consumers that want owned
//! `Arc<R::Mutex<...>>` storage layer `alloc` on top, same as the
//! tokio profile.
//!
//! **API divergence from `std::sync::Mutex` is expected**:
//! `critical_section::Mutex::lock(|cs| { /* &RefCell access */ })` is
//! a closure-shaped API, distinct from `std::sync::Mutex::lock()`
//! which returns a `MutexGuard`. The per-runtime alias surface
//! intentionally leaves the call-site API profile-specific — generic
//! code over `R: Runtime` parameterises the *storage type*
//! `R::Mutex<T>` but locks against profile-aware wrappers (this is
//! the same shape `Session<R: Runtime>` will pick up when its
//! `Arc<R::Mutex<...>>` field migrates per the §5.P "Session struct
//! last" gate).
//!
//! ## Why `RwLock` collapses to `Mutex`
//!
//! Single-core, interrupt-driven execution means there is no
//! observable multi-reader concurrency: any "reader" runs atomically
//! within the critical section (interrupts disabled). The shared-read
//! semantic that distinguishes `RwLock` from `Mutex` on multi-core AP
//! is therefore unobservable on this profile; aliasing both to the
//! same `critical_section::Mutex<RefCell<T>>` is the textbook
//! collapse. The trait-level bound difference (`T: Send + Sync` for
//! `RwLock` vs `T: Send` for `Mutex`) is conservatively preserved at
//! the alias declaration — call sites that rely on the looser Mutex
//! bound still compile, and sites that read shared `&T` through the
//! RwLock alias retain the `Sync` requirement on `T` they would have
//! had under a true reader-writer lock.
//!
//! ## Future MCU profile fork
//!
//! A separate `wz-runtime-embassy` crate (if it lands) would expose
//! the same `sync::Mutex` / `sync::RwLock` names bound to
//! `embassy_sync::Mutex<RawMutex, T>` / `embassy_sync::RwLock<RawMutex,
//! T>` for the async-executor flavour of the MCU profile. The
//! per-runtime alias surface keeps both flavours composable through a
//! cfg switch at the consumer's import line.

#[cfg(all(feature = "runtime", debug_assertions))]
use core::cell::Cell;
#[cfg(not(any(unix, windows)))]
use core::cell::RefCell;
#[cfg(feature = "runtime")]
use core::cell::UnsafeCell;
#[cfg(feature = "runtime")]
use core::marker::PhantomData;

/// MCU-profile mutual-exclusion lock alias (R311w option (a),
/// R311au scope C realisation).
///
/// Binds to `critical_section::Mutex<RefCell<T>>` — interrupt-
/// disabling lock with `RefCell<T>` interior for shared-mutable
/// access inside the critical section. See module doc for the full
/// rationale (Send + Sync bound, API divergence from
/// `std::sync::Mutex`, single-core IRQ-safe semantics).
///
/// Use this alias for new MCU-side code that wants to migrate
/// cleanly when the future `CoopRuntime` impl lands and `R::Mutex<T>`
/// generic dispatch becomes available. Direct
/// `critical_section::Mutex<RefCell<T>>` references should be
/// avoided in favour of this alias so a future
/// `wz-runtime-embassy::sync::Mutex` (or another MCU profile flavour)
/// can substitute without call-site churn.
#[cfg(not(any(unix, windows)))]
pub type Mutex<T> = critical_section::Mutex<RefCell<T>>;

/// On a host (a POSIX or Windows target) the lock is the value's own, the host's in its own bytes
/// (`wz_host_sync::in_place::Mutex`), because the session runs I/O inside it and a lock of the
/// whole process held through a blocking write would stop every other session of the program.
#[cfg(any(unix, windows))]
pub type Mutex<T> = wz_host_sync::in_place::Mutex<T>;

/// The cell a session's entropy source lies in, behind handles counted as `N` counts
/// ([`LockKind::hold_entropy`]).
#[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
pub type EntropyCell<N> = crate::link_cells::CellRc<crate::session_runtime::Drawer, N>;

/// How a [`CoopRuntime`](crate::CoopRuntime) locks the values it lends a session
/// (`Runtime::Mutex`): the profile's own lock ([`Shared`]), or none, where one lock of the
/// engine that owns every session already keeps each value to one thread at a time
/// ([`Confined`]).
#[cfg(feature = "runtime")]
pub trait LockKind: 'static {
    /// Whether the links of a session of this kind wait for room in place when a send asks them
    /// to (`SessionRuntime::LINKS_WAIT_FOR_ROOM`): only where nothing else runs beside the send
    /// that waits, so the wait holds up no read and no other send. Not by default, as a kind that
    /// says nothing of its engine's threads.
    const LINKS_WAIT_FOR_ROOM: bool = false;

    /// Whether every send of a session of this kind ends in the call that makes it
    /// (`SessionRuntime::SENDS_END_IN_CALL`).
    const SENDS_END_IN_CALL: bool = false;

    /// Whether a session of this kind is handed a key expression's message to go in the frame of
    /// the one made on it (`SessionRuntime::KEYS_GO_BESIDE`).
    const KEYS_GO_BESIDE: bool = true;

    /// The form a value of `T` is lent in.
    type Mutex<T>: Send + Sync + 'static
    where
        T: Send + 'static;

    /// `value`, in this kind's form.
    fn wrap<T: Send + 'static>(value: T) -> Self::Mutex<T>;

    /// Run `f` on the value of `mutex`, held.
    fn with<T: Send + 'static, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U;

    /// [`Self::with`] that does not wait: `None` when another thread holds `mutex` now, and `f`
    /// has not run.
    fn try_with<T: Send + 'static, U>(
        mutex: &Self::Mutex<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U> {
        Self::take(mutex, false, f)
    }

    /// [`Self::with`] where `wait`, [`Self::try_with`] otherwise, `f` named at one place
    /// (`Runtime::take_mutex_mut`).
    fn take<T: Send + 'static, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U>;

    /// The lock of a face's place ([`FacePlace`]), apart from how the kind holds the values it
    /// lends: the host's lock where several threads send on a face, a flag where one thread at a
    /// time reaches every place. A send on a face waits for a send on the same face whatever the
    /// kind's values are held by, so the place has a lock of its own.
    #[cfg(feature = "session-unicast")]
    type PlaceLock: wz_host_sync::ConstRawMutex
        + wz_host_sync::NotedRawMutex
        + Send
        + Sync
        + 'static;

    /// How the handles on the parts of one link of a session of this kind are counted (its pump,
    /// its actions, its sink): each such handle is held by its face alone, so they are counted for
    /// one task even where several threads drive the session's faces, whose parts then move
    /// between threads only whole (`crate::link_cells::FaceParts`). Its table flag is
    /// [`Self::Flag`], and what the links share is counted as [`Self::SharedCount`].
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type LinkCount: crate::link_cells::CountKind<Flag = Self::Flag, Shared = Self::SharedCount>;

    /// How the handles on what a session's faces share are counted (the session's entropy, a
    /// port several links read from): for one task, or across threads where several threads
    /// drive the faces. Its table flag is [`Self::Flag`].
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type SharedCount: crate::link_cells::CountKind<Flag = Self::Flag>;

    /// The session's entropy source, `source`, behind the first handle of [`Self::SharedCount`],
    /// held as the kind holds the values it lends, or the bytes of the cell the heap refused,
    /// `source` let go of.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    fn hold_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize>;

    /// What a source of `S` is held in behind the handles of [`Self::SharedCount`]: the value
    /// whose cell [`Self::place_entropy`] makes, of a size the plan of a session reads.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type EntropyHeld<S: wz_session_core::entropy::EntropySource + Send + 'static>;

    /// [`Self::hold_entropy`], its cell made at `at` ([`crate::link_cells::CellRc::in_place`]),
    /// a cell of a [`Self::EntropyHeld`] of `S` counted as [`Self::SharedCount`] counts.
    ///
    /// # Safety
    /// As `CellRc::in_place`'s, for that cell.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    unsafe fn place_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount>;

    /// How the actions of a link of a session of this kind hold its two halves, the link's state
    /// and the session's kernel (`SessionRuntime::Shared`): beside them in their own cell,
    /// reached by references that count nothing, where an engine places each link's actions in a
    /// cell of its own; each in a counted cell of the heap where the session shares them as values.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type Halves: crate::link_cells::HalvesForm;

    /// A flag the session's holders write without a lock, and the flag of a table's cell
    /// (`SessionRuntime::Flag`): a cell where one task holds them, an atomic where threads do.
    #[cfg(feature = "session-unicast")]
    type Flag: wz_session_core::byte_cells::CellFlag + Send;

    /// A word the session's holders write without a lock (`SessionRuntime::Word`), in the form
    /// [`Self::Flag`] is.
    #[cfg(feature = "session-unicast")]
    type Word: wz_session_core::runtime_cell::WordCell + Send;

    /// A count the session's holders write without a lock (`SessionRuntime::Count`), in the form
    /// [`Self::Flag`] is, at 32 bits whatever the kind.
    #[cfg(feature = "session-unicast")]
    type Count: wz_session_core::runtime_cell::CountCell + Send;

    /// A value with a lock of its own (`SessionRuntime::OwnLock`), reached by several of the
    /// session's holders each on a path of its own: a lock where several threads drive the
    /// session's faces, the value as the kind holds the rest where one lock keeps every value to
    /// one thread.
    #[cfg(feature = "session-unicast")]
    type OwnLock<T>: Send + Sync + 'static
    where
        T: Send + 'static;

    /// `value` in a new [`Self::OwnLock`].
    #[cfg(feature = "session-unicast")]
    fn own_lock<T: Send + 'static>(value: T) -> Self::OwnLock<T>;

    /// Run `f` on the value of `lock`, waiting for its holder.
    #[cfg(feature = "session-unicast")]
    fn with_own<T: Send + 'static, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U;

    /// A value the session's holders reach one at a time (`SessionRuntime::Local`): a
    /// `RefCell` where one task holds them, a lock of its own where threads do.
    #[cfg(feature = "session-unicast")]
    type Local<T>
    where
        T: Send + 'static;

    /// `value` in a new [`Self::Local`].
    #[cfg(feature = "session-unicast")]
    fn new_local<T: Send + 'static>(value: T) -> Self::Local<T>;

    /// Run `f` on the value of `local`, which no other holder reaches meanwhile.
    /// [`LocalHeld`](wz_session_core::link::LocalHeld), and `f` not run, when this task reaches
    /// the value again from inside its own access, which one task's `RefCell` can tell.
    #[cfg(feature = "session-unicast")]
    fn with_local<T: Send + 'static, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, wz_session_core::link::LocalHeld>;
}

/// How a session holds what its holders write without a lock: the handles' counts, the flags,
/// words and counts, and a value reached one holder at a time ([`LockKind`]'s items of those
/// names). One task's cells ([`HeldByOneTask`]), or the atomics of several threads
/// ([`HeldByThreads`]); a lock kind chooses one, and a [`Confined`] kind its owner's.
#[cfg(feature = "session-unicast")]
pub trait Holders: 'static {
    /// [`LockKind::LinkCount`].
    #[cfg(not(feature = "session-slot"))]
    type LinkCount: crate::link_cells::CountKind<Flag = Self::Flag, Shared = Self::SharedCount>;

    /// [`LockKind::SharedCount`].
    #[cfg(not(feature = "session-slot"))]
    type SharedCount: crate::link_cells::CountKind<Flag = Self::Flag>;

    /// [`LockKind::hold_entropy`] of a [`Confined`] kind whose owner is `O`.
    #[cfg(not(feature = "session-slot"))]
    fn hold_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static, O: ConfinedOwner>(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize>;

    /// [`LockKind::EntropyHeld`] of a [`Confined`] kind whose owner is `O`.
    #[cfg(not(feature = "session-slot"))]
    type EntropyHeld<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    >;

    /// [`LockKind::place_entropy`] of a [`Confined`] kind whose owner is `O`.
    ///
    /// # Safety
    /// As [`LockKind::place_entropy`]'s.
    #[cfg(not(feature = "session-slot"))]
    unsafe fn place_entropy<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    >(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount>;

    /// [`LockKind::Flag`].
    type Flag: wz_session_core::byte_cells::CellFlag + Send;

    /// [`LockKind::Word`].
    type Word: wz_session_core::runtime_cell::WordCell + Send;

    /// [`LockKind::Count`].
    type Count: wz_session_core::runtime_cell::CountCell + Send;

    /// [`LockKind::Local`].
    type Local<T>
    where
        T: Send + 'static;

    /// [`LockKind::new_local`].
    fn new_local<T: Send + 'static>(value: T) -> Self::Local<T>;

    /// [`LockKind::with_local`].
    fn with_local<T: Send + 'static, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, wz_session_core::link::LocalHeld>;

    /// [`LockKind::OwnLock`] of a [`Confined`] kind whose owner is `O`.
    type OwnLock<T, O>: Send + Sync + 'static
    where
        T: Send + 'static,
        O: ConfinedOwner;

    /// [`LockKind::own_lock`].
    fn own_lock<T: Send + 'static, O: ConfinedOwner>(value: T) -> Self::OwnLock<T, O>;

    /// [`LockKind::with_own`].
    fn with_own<T: Send + 'static, O: ConfinedOwner, U>(
        lock: &Self::OwnLock<T, O>,
        f: impl FnOnce(&mut T) -> U,
    ) -> U;
}

/// What one holder at a time holds, its words of the kind `W`: handles counted with plain loads
/// and stores, flags and counts that are cells, a value reached through a `RefCell`. Only the
/// words differ between its two kinds ([`HeldByOneTask`], [`HeldUnderOneLock`]).
#[cfg(feature = "session-unicast")]
pub struct HeldOneAtATime<W>(PhantomData<fn() -> W>);

/// What one task at a time holds, its words cells too. A session's handles are not `Send` here,
/// so nothing written without a lock is reached by two threads.
#[cfg(feature = "session-unicast")]
pub type HeldByOneTask = HeldOneAtATime<core::cell::Cell<u64>>;

/// What threads hold one at a time under their owner's one lock ([`Confined`]), its words the
/// atomic word of the target (`wz_session_core::runtime_cell::AtomicWord`): a word is written
/// under that lock and read by a thread that holds nothing (a link's due, the bound over the
/// links' dues, the session's own due), as a wait reads it before it takes the lock. Every other
/// value is reached under the lock alone.
#[cfg(feature = "session-unicast")]
pub type HeldUnderOneLock = HeldOneAtATime<wz_session_core::runtime_cell::AtomicWord>;

#[cfg(feature = "session-unicast")]
impl<W: wz_session_core::runtime_cell::WordCell + Send + 'static> Holders for HeldOneAtATime<W> {
    #[cfg(not(feature = "session-slot"))]
    type LinkCount = crate::link_cells::OneTask;
    #[cfg(not(feature = "session-slot"))]
    type SharedCount = crate::link_cells::OneTask;
    // One task's handles reach the source through a `RefCell`, which refuses a draw made from
    // inside a draw as no entropy.
    #[cfg(not(feature = "session-slot"))]
    #[inline]
    fn hold_entropy<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    >(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize> {
        crate::session_runtime::try_held_by_one_task(source)
    }

    #[cfg(not(feature = "session-slot"))]
    type EntropyHeld<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    > = core::cell::RefCell<S>;

    #[cfg(not(feature = "session-slot"))]
    #[inline]
    unsafe fn place_entropy<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    >(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount> {
        // SAFETY: the caller's.
        unsafe { crate::session_runtime::placed_by_one_task(source, at) }
    }

    type Flag = core::cell::Cell<bool>;
    type Word = W;
    type Count = core::cell::Cell<u32>;
    type Local<T>
        = core::cell::RefCell<T>
    where
        T: Send + 'static;

    #[inline]
    fn new_local<T: Send + 'static>(value: T) -> Self::Local<T> {
        core::cell::RefCell::new(value)
    }

    #[inline]
    fn with_local<T: Send + 'static, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, wz_session_core::link::LocalHeld> {
        match local.try_borrow_mut() {
            Ok(mut value) => Ok(f(&mut value)),
            Err(_) => Err(wz_session_core::link::LocalHeld),
        }
    }

    // One thread at a time reaches every value, so a lock of the value's own would keep out no
    // one: the value is held as its owner holds the rest, and a try never finds another holder.
    type OwnLock<T, O>
        = OwnerHeld<T, O>
    where
        T: Send + 'static,
        O: ConfinedOwner;

    #[inline]
    fn own_lock<T: Send + 'static, O: ConfinedOwner>(value: T) -> Self::OwnLock<T, O> {
        OwnerHeld::new(value)
    }

    #[inline]
    fn with_own<T: Send + 'static, O: ConfinedOwner, U>(
        lock: &Self::OwnLock<T, O>,
        f: impl FnOnce(&mut T) -> U,
    ) -> U {
        lock.with(f)
    }
}

/// What several threads of a host hold, each driving faces of one session: the handles on what
/// the faces share counted as an `Arc`'s are, a face's own link handles for one task and moved
/// with the face whole, flags, words and counts that are atomics, and a value reached one holder
/// at a time behind a lock of its own.
#[cfg(all(
    feature = "session-unicast",
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
pub enum HeldByThreads {}

#[cfg(all(
    feature = "session-unicast",
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
impl Holders for HeldByThreads {
    #[cfg(not(feature = "session-slot"))]
    type LinkCount = crate::link_cells::OneFace;
    #[cfg(not(feature = "session-slot"))]
    type SharedCount = crate::link_cells::Atomic;
    // The source is reached under the owner's lock, as the session's values are: each draw is
    // made by the thread that holds it.
    #[cfg(not(feature = "session-slot"))]
    #[inline]
    fn hold_entropy<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    >(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize> {
        crate::session_runtime::try_held_across_threads(OwnerHeld::<S, O>::new(source))
    }

    #[cfg(not(feature = "session-slot"))]
    type EntropyHeld<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    > = OwnerHeld<S, O>;

    #[cfg(not(feature = "session-slot"))]
    #[inline]
    unsafe fn place_entropy<
        S: wz_session_core::entropy::EntropySource + Send + 'static,
        O: ConfinedOwner,
    >(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount> {
        // SAFETY: the caller's.
        unsafe { crate::session_runtime::placed_across_threads(OwnerHeld::<S, O>::new(source), at) }
    }

    type Flag = crate::atomic::AtomicBool;
    type Word = crate::atomic::AtomicU64;
    type Count = crate::atomic::AtomicU32;
    type Local<T>
        = wz_host_sync::in_place::Mutex<T>
    where
        T: Send + 'static;

    #[inline]
    fn new_local<T: Send + 'static>(value: T) -> Self::Local<T> {
        wz_host_sync::in_place::Mutex::new(value)
    }

    #[inline]
    fn with_local<T: Send + 'static, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, wz_session_core::link::LocalHeld> {
        Ok(local.with_called(f))
    }

    // Several threads reach the value, each on a path of its own: the host's lock, which a try
    // finds held while another thread has the value.
    type OwnLock<T, O>
        = wz_host_sync::in_place::Mutex<T>
    where
        T: Send + 'static,
        O: ConfinedOwner;

    #[inline]
    fn own_lock<T: Send + 'static, O: ConfinedOwner>(value: T) -> Self::OwnLock<T, O> {
        wz_host_sync::in_place::Mutex::new(value)
    }

    #[inline]
    fn with_own<T: Send + 'static, O: ConfinedOwner, U>(
        lock: &Self::OwnLock<T, O>,
        f: impl FnOnce(&mut T) -> U,
    ) -> U {
        f(&mut lock.lock())
    }
}

/// A lock kind's items of what its session writes without a lock, those of `$holders`
/// ([`Holders`]).
#[cfg(feature = "session-unicast")]
macro_rules! holders_of {
    ($holders:ty) => {
        #[cfg(not(feature = "session-slot"))]
        type LinkCount = <$holders as Holders>::LinkCount;
        #[cfg(not(feature = "session-slot"))]
        type SharedCount = <$holders as Holders>::SharedCount;
        type Flag = <$holders as Holders>::Flag;
        type Word = <$holders as Holders>::Word;
        type Count = <$holders as Holders>::Count;
        type Local<T>
            = <$holders as Holders>::Local<T>
        where
            T: Send + 'static;

        #[inline]
        fn new_local<T: Send + 'static>(value: T) -> Self::Local<T> {
            <$holders as Holders>::new_local(value)
        }

        #[inline]
        fn with_local<T: Send + 'static, U>(
            local: &Self::Local<T>,
            f: impl FnOnce(&mut T) -> U,
        ) -> Result<U, wz_session_core::link::LocalHeld> {
            <$holders as Holders>::with_local(local, f)
        }
    };
}

/// A flag that locks a face's place no change of which is asked inside a hold of it: the owner
/// asks each under the lock every hold lies under, or on the one thread of a build whose holds run
/// none of the program's code. Every change finds the place free, so none is kept for its next
/// holder; a debug build fails one asked inside a hold.
#[cfg(feature = "session-unicast")]
#[repr(transparent)]
pub struct UnnestedFlag(wz_host_sync::Flag);

// SAFETY: every method is the flag's own, and the flag is this one's one field, at its place.
#[cfg(feature = "session-unicast")]
unsafe impl wz_host_sync::RawMutex for UnnestedFlag {
    #[inline]
    unsafe fn init_at(place: core::ptr::NonNull<Self>) {
        // SAFETY: `place` is valid for writes of a `Self` (the caller's contract), which is a
        // flag's bytes.
        unsafe { <wz_host_sync::Flag as wz_host_sync::RawMutex>::init_at(place.cast()) }
    }

    const WAITS: bool = <wz_host_sync::Flag as wz_host_sync::RawMutex>::WAITS;

    #[inline]
    fn lock(&self) {
        self.0.lock();
    }

    #[inline]
    fn try_lock(&self) -> bool {
        self.0.try_lock()
    }

    #[inline]
    unsafe fn unlock(&self) {
        // SAFETY: the caller holds the flag (the trait's contract).
        unsafe { self.0.unlock() }
    }
}

// SAFETY: as the flag's own.
#[cfg(feature = "session-unicast")]
unsafe impl wz_host_sync::ConstRawMutex for UnnestedFlag {
    const INIT: Self = Self(wz_host_sync::Flag::new());
}

// SAFETY: no note is ever left to such a place: every leave finds it free (the owner's contract
// above), takes it as a try of the flag does, and makes what it would have left; a debug build
// fails one that finds it held.
#[cfg(feature = "session-unicast")]
unsafe impl wz_host_sync::NotedRawMutex for UnnestedFlag {
    const KEEPS: bool = false;

    #[inline]
    fn lock_noted(&self) -> u8 {
        self.0.lock();
        0
    }

    #[inline]
    fn leave(&self, _notes: u8) -> bool {
        let took = self.0.try_lock();
        debug_assert!(
            took,
            "a change of a place that keeps none is asked inside a hold of it"
        );
        took
    }

    #[inline]
    fn leave_held(&self, _notes: u8) -> bool {
        false
    }

    #[inline]
    unsafe fn unlock_noted(&self) -> u8 {
        // SAFETY: the caller holds the flag (the trait's contract).
        unsafe { self.0.unlock() };
        0
    }

    #[inline]
    unsafe fn take_notes(&self) -> u8 {
        0
    }

    #[inline]
    fn noted(&self) -> u8 {
        0
    }
}

/// The profile's lock ([`Mutex`]): a critical section, or on a host (a POSIX or Windows target)
/// the value's own lock. What every runtime that is not told otherwise lends.
#[cfg(feature = "runtime")]
pub struct Shared;

#[cfg(feature = "runtime")]
impl LockKind for Shared {
    type Mutex<T>
        = crate::sync::Mutex<T>
    where
        T: Send + 'static;

    #[inline]
    fn wrap<T: Send + 'static>(value: T) -> Self::Mutex<T> {
        #[cfg(not(any(unix, windows)))]
        {
            critical_section::Mutex::new(RefCell::new(value))
        }
        #[cfg(any(unix, windows))]
        {
            wz_host_sync::in_place::Mutex::new(value)
        }
    }

    // On a host the take and the release are each a call of the lock's one body
    // (`Mutex::with_called`): this is instantiated for every value and closure of the session's
    // code, and a release in line would be carried into each of them.
    #[inline]
    fn with<T: Send + 'static, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U {
        #[cfg(not(any(unix, windows)))]
        {
            crate::cs::with(|cs| f(&mut *mutex.borrow(cs).borrow_mut()))
        }
        #[cfg(any(unix, windows))]
        {
            mutex.with_called(f)
        }
    }

    /// On a host each value has its lock and another thread may hold it; under a critical
    /// section no other context runs while this one does, so there is never a holder to find and
    /// `f` always runs.
    #[inline]
    fn take<T: Send + 'static, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U> {
        #[cfg(not(any(unix, windows)))]
        {
            let _ = wait;
            Some(Self::with(mutex, f))
        }
        #[cfg(any(unix, windows))]
        {
            let held = if wait {
                Some(mutex.lock_called())
            } else {
                mutex.try_lock()
            };
            held.map(|mut held| f(&mut held))
        }
    }

    #[cfg(feature = "session-unicast")]
    holders_of!(HeldByOneTask);

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    fn hold_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize> {
        crate::session_runtime::try_held_by_one_task(source)
    }

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type EntropyHeld<S: wz_session_core::entropy::EntropySource + Send + 'static> =
        core::cell::RefCell<S>;

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    unsafe fn place_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount> {
        // SAFETY: the caller's.
        unsafe { crate::session_runtime::placed_by_one_task(source, at) }
    }

    // A value of a lock of its own is held as the profile holds every value it lends: the
    // profile's lock, which a try finds held on a host while another thread has it.
    #[cfg(feature = "session-unicast")]
    type OwnLock<T>
        = Self::Mutex<T>
    where
        T: Send + 'static;

    #[cfg(feature = "session-unicast")]
    #[inline]
    fn own_lock<T: Send + 'static>(value: T) -> Self::OwnLock<T> {
        Self::wrap(value)
    }

    #[cfg(feature = "session-unicast")]
    #[inline]
    fn with_own<T: Send + 'static, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U {
        Self::with(lock, f)
    }

    // A face's place is the host's lock on a host, whose threads may each send on a face, and the
    // flag of one context on an image, whose one task holds every place.
    #[cfg(feature = "session-unicast")]
    type PlaceLock = wz_host_sync::HostLock;

    // A runtime of this kind shares a link's halves as values on the heap (`ShareValues`), each
    // kept by its handles' count.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type Halves = crate::link_cells::CountedHalves<crate::link_cells::OneTask>;
}

/// The owner of every value a runtime of [`Confined<Self>`](Confined) lends: an engine that
/// reaches each of its sessions only under one lock of its own.
///
/// # Safety
///
/// Every value made by a `CoopRuntime<_, _, Confined<Self>>` is reached by one thread at a time
/// for as long as it lives: each `Runtime::with_mutex_mut` / `try_with_mutex_mut` on it runs
/// under one lock the implementor's engine holds around every path to the session's state, or in
/// the one frame that owns the value, and nothing that holds such a value is handed out of that
/// lock to be used without it.
#[cfg(feature = "runtime")]
pub unsafe trait ConfinedOwner: 'static {
    /// Whether the links of the owner's sessions wait for room in place
    /// ([`LockKind::LINKS_WAIT_FOR_ROOM`]): an owner whose one thread runs one link says so.
    const LINKS_WAIT_FOR_ROOM: bool = false;

    /// Whether every send of the owner's sessions ends in the call that makes it
    /// ([`LockKind::SENDS_END_IN_CALL`]).
    const SENDS_END_IN_CALL: bool = false;

    /// Whether the owner hands its sessions a key expression's message to go in the frame of the
    /// one made on it ([`LockKind::KEYS_GO_BESIDE`]).
    const KEYS_GO_BESIDE: bool = true;

    /// The lock of a face's place in a runtime of this owner ([`LockKind::PlaceLock`]): a flag
    /// where the owner's lock keeps every send to one thread at a time, the host's lock where a
    /// send on a face is made beside that lock.
    #[cfg(feature = "session-unicast")]
    type PlaceLock: wz_host_sync::ConstRawMutex
        + wz_host_sync::NotedRawMutex
        + Send
        + Sync
        + 'static;

    /// How the owner's sessions hold what their holders write without a lock: one task's cells
    /// where one thread at a time reaches every value, atomics where several threads each reach
    /// some of them.
    #[cfg(feature = "session-unicast")]
    type Holders: Holders;
}

/// No lock of the value's own: the values are [`OwnerHeld`], reached under the lock of `O`'s
/// engine ([`ConfinedOwner`]). A lock here would be a second one around what that lock already
/// keeps to one thread, taken and let go at every one of the session's accesses.
#[cfg(feature = "runtime")]
pub struct Confined<O: ConfinedOwner>(PhantomData<fn() -> O>);

#[cfg(feature = "runtime")]
impl<O: ConfinedOwner> LockKind for Confined<O> {
    const LINKS_WAIT_FOR_ROOM: bool = O::LINKS_WAIT_FOR_ROOM;
    const SENDS_END_IN_CALL: bool = O::SENDS_END_IN_CALL;
    const KEYS_GO_BESIDE: bool = O::KEYS_GO_BESIDE;

    type Mutex<T>
        = OwnerHeld<T, O>
    where
        T: Send + 'static;

    #[inline]
    fn wrap<T: Send + 'static>(value: T) -> Self::Mutex<T> {
        OwnerHeld::new(value)
    }

    #[inline]
    fn with<T: Send + 'static, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U {
        mutex.with(f)
    }

    /// No other thread reaches the value (`O`'s contract), so there is never another holder to
    /// find and `f` always runs. The one holder a try could meet is a hold of the value the
    /// calling thread is inside, which the session's code never tries; a face's place, whose
    /// handles do, has a lock of its own (`FacePlace::try_lend`).
    #[inline]
    fn take<T: Send + 'static, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U> {
        let _ = wait;
        Some(mutex.with(f))
    }

    #[cfg(feature = "session-unicast")]
    holders_of!(O::Holders);

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    fn hold_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize> {
        <O::Holders as Holders>::hold_entropy::<S, O>(source)
    }

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type EntropyHeld<S: wz_session_core::entropy::EntropySource + Send + 'static> =
        <O::Holders as Holders>::EntropyHeld<S, O>;

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    unsafe fn place_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount> {
        // SAFETY: the caller's.
        unsafe { <O::Holders as Holders>::place_entropy::<S, O>(source, at) }
    }

    // A value of a lock of its own is held as the owner's holders hold such values
    // (`Holders::OwnLock`).
    #[cfg(feature = "session-unicast")]
    type OwnLock<T>
        = <O::Holders as Holders>::OwnLock<T, O>
    where
        T: Send + 'static;

    #[cfg(feature = "session-unicast")]
    #[inline]
    fn own_lock<T: Send + 'static>(value: T) -> Self::OwnLock<T> {
        <O::Holders as Holders>::own_lock::<T, O>(value)
    }

    #[cfg(feature = "session-unicast")]
    #[inline]
    fn with_own<T: Send + 'static, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U {
        <O::Holders as Holders>::with_own::<T, O, U>(lock, f)
    }

    #[cfg(feature = "session-unicast")]
    type PlaceLock = O::PlaceLock;

    // The engine that owns the values places each link's actions in a cell of its own, and the
    // halves beside them there.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type Halves = crate::link_cells::PlacedHalves;
}

/// `K`, each part of its links made of the tables its session lent and of nothing else
/// ([`OnLent`](crate::link_cells::OnLent)): the kind of a session that lends its links every table
/// at its open, before any link opens, so neither its stacks nor its transport name the heap for a
/// link's cell or buffers. Every other item is `K`'s.
#[cfg(all(
    feature = "runtime",
    feature = "session-unicast",
    not(feature = "session-slot")
))]
pub struct LinksLent<K: LockKind>(PhantomData<fn() -> K>);

#[cfg(all(
    feature = "runtime",
    feature = "session-unicast",
    not(feature = "session-slot")
))]
impl<K: LockKind> LockKind for LinksLent<K> {
    const LINKS_WAIT_FOR_ROOM: bool = K::LINKS_WAIT_FOR_ROOM;
    const SENDS_END_IN_CALL: bool = K::SENDS_END_IN_CALL;
    const KEYS_GO_BESIDE: bool = K::KEYS_GO_BESIDE;

    type Mutex<T>
        = K::Mutex<T>
    where
        T: Send + 'static;

    #[inline]
    fn wrap<T: Send + 'static>(value: T) -> Self::Mutex<T> {
        K::wrap(value)
    }

    #[inline]
    fn with<T: Send + 'static, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U {
        K::with(mutex, f)
    }

    #[inline]
    fn take<T: Send + 'static, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U> {
        K::take(mutex, wait, f)
    }

    type PlaceLock = K::PlaceLock;

    type OwnLock<T>
        = K::OwnLock<T>
    where
        T: Send + 'static;

    #[inline]
    fn own_lock<T: Send + 'static>(value: T) -> Self::OwnLock<T> {
        K::own_lock(value)
    }

    #[inline]
    fn with_own<T: Send + 'static, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U {
        K::with_own(lock, f)
    }
    type LinkCount = crate::link_cells::OnLent<K::LinkCount>;
    type SharedCount = K::SharedCount;

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    fn hold_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize> {
        K::hold_entropy(source)
    }

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type EntropyHeld<S: wz_session_core::entropy::EntropySource + Send + 'static> =
        K::EntropyHeld<S>;

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    unsafe fn place_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount> {
        // SAFETY: the caller's.
        unsafe { K::place_entropy(source, at) }
    }
    type Halves = K::Halves;
    type Flag = K::Flag;
    type Word = K::Word;
    type Count = K::Count;
    type Local<T>
        = K::Local<T>
    where
        T: Send + 'static;

    #[inline]
    fn new_local<T: Send + 'static>(value: T) -> Self::Local<T> {
        K::new_local(value)
    }

    #[inline]
    fn with_local<T: Send + 'static, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, wz_session_core::link::LocalHeld> {
        K::with_local(local, f)
    }
}

/// `K`, each link's buffers its pipeline's ([`Piped`](crate::link_cells::Piped)): the kind of a
/// session whose links take the batches of each priority's queue and their pool of receive buffers
/// of the heap, as zenoh's pipeline shapes a link's, whatever `K` says of where the rest of a
/// link's parts lie (`docs/design/link-buffer-supply.md` section 3). Every other item is `K`'s.
#[cfg(all(
    feature = "runtime",
    feature = "link-pipeline",
    not(feature = "session-slot")
))]
pub struct LinksPiped<K: LockKind>(PhantomData<fn() -> K>);

#[cfg(all(
    feature = "runtime",
    feature = "link-pipeline",
    not(feature = "session-slot")
))]
impl<K: LockKind> LockKind for LinksPiped<K> {
    const LINKS_WAIT_FOR_ROOM: bool = K::LINKS_WAIT_FOR_ROOM;
    const SENDS_END_IN_CALL: bool = K::SENDS_END_IN_CALL;
    const KEYS_GO_BESIDE: bool = K::KEYS_GO_BESIDE;

    type Mutex<T>
        = K::Mutex<T>
    where
        T: Send + 'static;

    #[inline]
    fn wrap<T: Send + 'static>(value: T) -> Self::Mutex<T> {
        K::wrap(value)
    }

    #[inline]
    fn with<T: Send + 'static, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U {
        K::with(mutex, f)
    }

    #[inline]
    fn take<T: Send + 'static, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U> {
        K::take(mutex, wait, f)
    }

    type PlaceLock = K::PlaceLock;

    type OwnLock<T>
        = K::OwnLock<T>
    where
        T: Send + 'static;

    #[inline]
    fn own_lock<T: Send + 'static>(value: T) -> Self::OwnLock<T> {
        K::own_lock(value)
    }

    #[inline]
    fn with_own<T: Send + 'static, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U {
        K::with_own(lock, f)
    }
    type LinkCount = crate::link_cells::Piped<K::LinkCount>;
    type SharedCount = K::SharedCount;

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    fn hold_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
    ) -> Result<EntropyCell<Self::SharedCount>, usize> {
        K::hold_entropy(source)
    }

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    type EntropyHeld<S: wz_session_core::entropy::EntropySource + Send + 'static> =
        K::EntropyHeld<S>;

    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[inline]
    unsafe fn place_entropy<S: wz_session_core::entropy::EntropySource + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> EntropyCell<Self::SharedCount> {
        // SAFETY: the caller's.
        unsafe { K::place_entropy(source, at) }
    }
    type Halves = K::Halves;
    type Flag = K::Flag;
    type Word = K::Word;
    type Count = K::Count;
    type Local<T>
        = K::Local<T>
    where
        T: Send + 'static;

    #[inline]
    fn new_local<T: Send + 'static>(value: T) -> Self::Local<T> {
        K::new_local(value)
    }

    #[inline]
    fn with_local<T: Send + 'static, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, wz_session_core::link::LocalHeld> {
        K::with_local(local, f)
    }
}

/// A value of a session reached only under the lock of the engine `O` that owns the session, and
/// so taking no lock of its own: [`Self::with`] is the closure called on the value.
///
/// A value is never taken inside its own hold: the session's code does not nest one value in
/// itself (a lock of the value would wait on itself there). A debug build checks it, and fails at
/// the nested take instead of handing out a second `&mut`. A release build keeps no mark of a
/// hold on the value, so its every take is the closure's call alone; the one value whose handles
/// try it from inside its own hold, a face's place, keeps its own (`FacePlace::try_lend`).
///
/// A debug build on `std`'s thread-locals also checks that every take made since a second thread
/// first took the value held one lock in common (`crate::lockset`), and fails the take that held
/// none: the check the owner's contract is tested by, not the contract.
#[cfg(feature = "runtime")]
pub struct OwnerHeld<T, O: ConfinedOwner> {
    value: UnsafeCell<T>,
    /// Whether a closure is inside the value now.
    #[cfg(debug_assertions)]
    inside: Cell<bool>,
    /// The locks every take of the value held since a second thread took it.
    #[cfg(all(debug_assertions, feature = "std"))]
    locks: crate::lockset::Lockset,
    owner: PhantomData<fn() -> O>,
}

// SAFETY: the value is reached only inside `with`, and `O`'s `unsafe impl ConfinedOwner`
// states that its calls are made by one thread at a time, which is what `Sync` asks of
// a value that is `Send`. The debug build's flag is read and written inside the same calls.
#[cfg(feature = "runtime")]
unsafe impl<T: Send, O: ConfinedOwner> Sync for OwnerHeld<T, O> {}

#[cfg(feature = "runtime")]
impl<T, O: ConfinedOwner> OwnerHeld<T, O> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            value: UnsafeCell::new(value),
            #[cfg(debug_assertions)]
            inside: Cell::new(false),
            #[cfg(all(debug_assertions, feature = "std"))]
            locks: crate::lockset::Lockset::new(),
            owner: PhantomData,
        }
    }

    /// Run `f` on the value.
    #[inline]
    pub fn with<U>(&self, f: impl FnOnce(&mut T) -> U) -> U {
        #[cfg(all(debug_assertions, feature = "std"))]
        let _serial = self.locks.take(core::any::type_name::<T>());
        #[cfg(debug_assertions)]
        let _inside = Inside::enter(&self.inside);
        // SAFETY: one thread at a time calls this (`O`'s contract), and the value is not taken
        // inside its own hold (checked in a debug build), so no other reference to it lives while
        // `f` runs.
        f(unsafe { &mut *self.value.get() })
    }
}

/// A closure inside an [`OwnerHeld`], from [`Inside::enter`] to drop, on return and on unwind
/// alike: what lets a debug build fail a take nested in the hold of the same value.
#[cfg(all(feature = "runtime", debug_assertions))]
struct Inside<'a>(&'a Cell<bool>);

#[cfg(all(feature = "runtime", debug_assertions))]
impl<'a> Inside<'a> {
    fn enter(inside: &'a Cell<bool>) -> Self {
        assert!(
            !inside.replace(true),
            "a session's value is taken again inside its own hold"
        );
        Self(inside)
    }
}

#[cfg(all(feature = "runtime", debug_assertions))]
impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// A face's lock of the raw lock kind `K` names ([`LockKind::PlaceLock`]) over a value of kind
/// `T` that names its own empty state: the lock under a [`FacePlace`], and the place of a value
/// that keeps more than a transport or none in no more room than the value (`faces::FaceSite`).
/// The lock is not reentrant: a try made inside a hold of the place on the same thread finds it
/// held, whatever the lock is.
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
pub struct PlaceLock<K: LockKind, T: Send + 'static> {
    place: wz_host_sync::in_place::Mutex<T, K::PlaceLock>,
}

#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl<K: LockKind, T: Send + 'static> PlaceLock<K, T> {
    /// Whether a take of the place can wait for a hold another thread has: the host's lock can,
    /// a flag of one thread at a time never does.
    pub const WAITS: bool = <K::PlaceLock as wz_host_sync::RawMutex>::WAITS;

    /// A place that holds `value`.
    pub fn new(value: T) -> Self {
        Self {
            place: wz_host_sync::in_place::Mutex::const_new(
                <K::PlaceLock as wz_host_sync::ConstRawMutex>::INIT,
                value,
            ),
        }
    }

    /// `f` on the place's value, waiting for whatever holds it now. A debug build fails a wait
    /// made under a lock of a later rank ([`HoldRank`]).
    pub fn with_place<U>(&self, f: impl FnOnce(&mut T) -> U) -> U {
        let _rank = place_waited::<K, _>(&self.place);
        f(&mut self.place.lock())
    }

    /// `f` on the place's value when no other thread holds it now, and wait for nothing: `None`,
    /// with `f` not run, while another thread holds it or the calling thread is inside a hold of
    /// it.
    pub fn try_with_place<U>(&self, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        let mut place = self.place.try_lock()?;
        let _rank = place_tried::<K, _>(&self.place);
        Some(f(&mut place))
    }

    /// [`Self::with_place`] as a value: the place's value, held until the hold drops, waiting for
    /// whatever holds it now.
    #[inline]
    pub fn hold_place(&self) -> PlaceHold<'_, K, T> {
        let rank = place_waited::<K, _>(&self.place);
        PlaceHold {
            hold: self.place.lock(),
            _rank: rank,
        }
    }

    /// [`Self::hold_place`] that waits for nothing, as [`Self::try_with_place`] finds the place:
    /// `None` while another thread holds it or the calling thread is inside a hold of it. A
    /// place found free keeps no note ([`wz_host_sync::NotedRawMutex`]).
    #[inline]
    pub fn try_hold_place(&self) -> Option<PlaceHold<'_, K, T>> {
        let hold = self.place.try_lock()?;
        let rank = place_tried::<K, _>(&self.place);
        Some(PlaceHold { hold, _rank: rank })
    }

    /// [`Self::hold_place`], with the notes left to the hold the take was handed, which the holder
    /// makes before it lets go ([`wz_host_sync::NotedRawMutex::lock_noted`]).
    #[inline]
    pub fn hold_place_noted(&self) -> (PlaceHold<'_, K, T>, u8) {
        let rank = place_waited::<K, _>(&self.place);
        let (hold, notes) = self.place.lock_noted();
        (PlaceHold { hold, _rank: rank }, notes)
    }

    /// [`Self::hold_place_noted`] within `wait_ns` of waiting, in the line of the threads that
    /// wait for the place, whose holder rings it as it lets go
    /// ([`wz_host_sync::NotedRawMutex::try_lock_noted_for`]): `None` once that time ran out with
    /// another thread holding it.
    #[inline]
    pub fn hold_place_noted_for(&self, wait_ns: u64) -> Option<(PlaceHold<'_, K, T>, u8)> {
        let rank = place_waited::<K, _>(&self.place);
        let (hold, notes) = self.place.try_lock_noted_for(wait_ns)?;
        Some((PlaceHold { hold, _rank: rank }, notes))
    }

    /// Leave `notes` to the place's holder ([`wz_host_sync::NotedRawMutex::leave`]), waiting for
    /// nothing: `None` while one holds it, whose let go is handed them ([`PlaceHold::let_go_noted`]);
    /// the place, held by this leave, where none did, the notes the caller's to make.
    #[inline]
    pub fn leave(&self, notes: u8) -> Option<PlaceHold<'_, K, T>> {
        let hold = self.place.leave(notes)?;
        let rank = place_tried::<K, _>(&self.place);
        Some(PlaceHold { hold, _rank: rank })
    }

    /// Leave `notes` to the place's holder where one has it, the place never held by this call
    /// ([`wz_host_sync::NotedRawMutex::leave_held`]): whether one had it.
    #[inline]
    pub fn leave_held(&self, notes: u8) -> bool {
        self.place.leave_held(notes)
    }

    /// The hold `rank` marks, kept without its guard ([`PlaceHold::keep`]), as one again.
    ///
    /// # Safety
    /// `rank` is what a hold of this place was kept as, and the hold was made again from it by no
    /// other call.
    #[inline]
    pub unsafe fn held_again(&self, rank: RankHeld) -> PlaceHold<'_, K, T> {
        PlaceHold {
            // SAFETY: the caller's contract: the hold's guard was forgotten as it was kept.
            hold: unsafe { self.place.held_again() },
            _rank: rank,
        }
    }

    /// Where the place's value lies, for the holder of a hold kept without its guard
    /// ([`PlaceHold::keep`]).
    #[inline]
    pub fn value_ptr(&self) -> *mut T {
        self.place.data_ptr()
    }

    /// The notes left to the place now: none while no thread holds it. Read by the tests of
    /// `faces` alone, so built where that module is.
    #[cfg(all(
        test,
        feature = "alloc",
        not(feature = "session-slot"),
        target_has_atomic = "ptr"
    ))]
    pub(crate) fn noted(&self) -> u8 {
        self.place.noted()
    }
}

/// The transport of one face of a session that keeps one for each face, behind the face's own
/// lock, of the raw lock kind `K` names ([`LockKind::PlaceLock`]): the place the face policy
/// keeps for a face, lent under the lock
/// ([`TransportPlace`](wz_session_core::transport_place::TransportPlace)). A face whose link is
/// not up holds none. The lock is the face's own, so a face's receive and a send on another face
/// do not wait for each other, and a send on this face waits only for what holds this face. The
/// lock is not reentrant: a try made inside a hold of the place on the same thread finds it held,
/// whatever the lock is.
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
pub struct FacePlace<K: LockKind, X: Send + 'static> {
    place: PlaceLock<K, Option<X>>,
}

/// What a lend of a [`FacePlace`] that does not wait came to ([`FacePlace::try_lend`]).
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
#[must_use = "a lend that found the face held ran nothing, and its caller waits for the holder"]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lend<U> {
    /// The face's transport was lent, and the call answered this.
    Lent(U),
    /// The face holds no transport: its link is not up. Nothing ran.
    Empty,
    /// Another thread holds the face now, or the calling thread is inside a hold of it. Nothing
    /// ran, and nothing waited.
    Held,
}

#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl<K: LockKind, X: Send + 'static> FacePlace<K, X> {
    /// Whether a take of the place can wait for a hold another thread has: the host's lock can,
    /// a flag of one thread at a time never does.
    pub const WAITS: bool = PlaceLock::<K, Option<X>>::WAITS;

    /// A place that holds no transport yet.
    pub fn empty() -> Self {
        Self {
            place: PlaceLock::new(None),
        }
    }

    /// Put `transport` in the place, as the face's link comes up, and answer the one it held.
    pub fn hold(&self, transport: X) -> Option<X> {
        self.with_place(|place| place.replace(transport))
    }

    /// Take the transport out of the place, as the face goes; `None` when it held none.
    pub fn take(&self) -> Option<X> {
        self.with_place(Option::take)
    }

    /// `f` on the place itself, waiting for whatever holds it now: a change of the transport
    /// made together with what lies beside the place, with no holder of the transport between.
    pub fn with_place<U>(&self, f: impl FnOnce(&mut Option<X>) -> U) -> U {
        self.place.with_place(f)
    }

    /// `f` on the place itself as a lend of it, waiting for whatever holds it now: a try made from
    /// inside `f` (by a value the place holds, as it drops there) finds the place held, as a try
    /// made inside a lend does ([`Self::try_lend`]), and never reaches it twice.
    pub fn with_place_lent<U>(&self, f: impl FnOnce(&mut Option<X>) -> U) -> U {
        self.with_place(f)
    }

    /// Lend the transport to `f` when no other thread holds the face now, and wait for nothing:
    /// a droppable send that finds the face held is dropped on this face alone, as zenoh-pico
    /// drops one that finds its transmit lock held
    /// (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
    /// `return _z_mutex_try_lock(&ztc->_mutex_tx);`). A try made inside a lend of the place on
    /// the calling thread finds it held: a handle that reaches the place from inside the holder's
    /// own step (a read of the face's facts) tries it.
    pub fn try_lend<U>(&self, f: impl FnOnce(&mut X) -> U) -> Lend<U> {
        match self.try_with_place(|place| place.as_mut().map(f)) {
            None => Lend::Held,
            Some(None) => Lend::Empty,
            Some(Some(answer)) => Lend::Lent(answer),
        }
    }

    /// Run `f` on what the place holds, a transport or none, when no other thread holds the face
    /// now, and wait for nothing: `None`, with `f` not run, while another thread holds it or the
    /// calling thread is inside a hold of it, as [`Self::try_lend`] finds it. What a holder that
    /// must not wait for the face (one that holds the session's lock) puts in the place or takes
    /// out of it goes through here.
    pub fn try_with_place<U>(&self, f: impl FnOnce(&mut Option<X>) -> U) -> Option<U> {
        self.place.try_with_place(f)
    }

    /// Lend the transport to `f`, waiting for whatever holds the face now; `None`, with `f` not
    /// run, while the place holds none. A debug build fails a wait made under a lock of a later
    /// rank ([`HoldRank`]): the session's lock is waited on inside a face's lend, so its holder
    /// only tries a face. A place whose take never waits ([`Self::WAITS`]) is lent anywhere.
    #[inline]
    pub fn lend<U>(&self, f: impl FnOnce(&mut X) -> U) -> Option<U> {
        self.with_place(|place| place.as_mut().map(f))
    }

    /// [`Self::with_place`] as a value: the place itself, a transport or none, held until the
    /// hold drops, waiting for whatever holds the face now. A debug build fails a wait made under
    /// a lock that bars one, as [`Self::lend`] does.
    #[inline]
    pub fn hold_place(&self) -> PlaceHold<'_, K, Option<X>> {
        self.place.hold_place()
    }

    /// [`Self::hold_place`] that waits for nothing, as [`Self::try_with_place`] finds the place:
    /// `None` while another thread holds it or the calling thread is inside a hold of it.
    #[inline]
    pub fn try_hold_place(&self) -> Option<PlaceHold<'_, K, Option<X>>> {
        self.place.try_hold_place()
    }
}

/// A hold of a [`PlaceLock`]'s value as a value of its own ([`PlaceLock::hold_place`]): the
/// place's lock, let go of as it drops.
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
pub struct PlaceHold<'a, K: LockKind, T: Send + 'static> {
    hold: wz_host_sync::in_place::MutexGuard<'a, T, K::PlaceLock>,
    /// Dropped last, once the hold is let go of.
    _rank: RankHeld,
}

#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl<'a, K: LockKind, T: Send + 'static> PlaceHold<'a, K, T> {
    /// The hold kept with no reference to its place, by a holder that has one: the place stays held
    /// until the hold is made again from the mark handed back and dropped
    /// ([`PlaceLock::held_again`]).
    #[inline]
    #[must_use = "the place stays held until the hold is made again"]
    pub fn keep(hold: Self) -> RankHeld {
        let PlaceHold { hold, _rank } = hold;
        core::mem::forget(hold);
        _rank
    }

    /// Let the place go where no note was left to the hold
    /// ([`wz_host_sync::NotedRawMutex::unlock_noted`]): `Err` is the hold, still held, with the
    /// notes taken out of it, which the holder makes before it lets go again.
    #[inline]
    pub fn let_go_noted(hold: Self) -> Result<(), (Self, u8)> {
        let PlaceHold { hold, _rank } = hold;
        match wz_host_sync::in_place::MutexGuard::unlock_noted(hold) {
            Ok(()) => Ok(()),
            Err((hold, notes)) => Err((PlaceHold { hold, _rank }, notes)),
        }
    }

    /// The notes left to the hold so far, taken out of the place: what a holder that lets go of
    /// what they were left about clears.
    #[inline]
    pub fn take_notes(hold: &Self) -> u8 {
        wz_host_sync::in_place::MutexGuard::take_notes(&hold.hold)
    }
}

#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl<K: LockKind, T: Send + 'static> core::ops::Deref for PlaceHold<'_, K, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.hold
    }
}

#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl<K: LockKind, T: Send + 'static> core::ops::DerefMut for PlaceHold<'_, K, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        &mut self.hold
    }
}

/// A face's place lends its transport under the face's lock, waiting for whatever holds it
/// ([`FacePlace::lend`]).
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl<K: LockKind, X: Send + 'static> wz_session_core::transport_place::TransportPlace
    for &FacePlace<K, X>
{
    type Transport = X;

    #[inline]
    fn lend<U>(&mut self, f: impl FnOnce(&mut X) -> U) -> Option<U> {
        FacePlace::lend(self, f)
    }
}

/// The locks a session whose faces are read beside its calls takes, by the one order a thread takes
/// them in: the session's reader's seat, then a face's read slot, then the session's send lock where
/// the faces share one, then the face's send place, then the session's lock. The one reader sits
/// in the seat while it reads, and a read holds its face's slot, lends the face's place to step
/// its link and waits for the session's lock inside, so a wait the other way (on a slot under a
/// place or the session's lock, on the send lock under a place, on a place under the session's
/// lock) is the edge that would close a cycle, and a debug build fails it at once
/// ([`RankHeld::waited`]). A try waits for nothing, so it closes no cycle and is made under any.
/// Locks of one rank are taken in an order of their own (the face table's), which is not checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoldRank {
    /// The session's reader's seat: what the one reader of the session's links holds across its
    /// read, before any face's read slot.
    Seat,
    /// A face's read slot: what the read holds across its step of the face.
    ReadSlot,
    /// The session's send lock, where the faces share one: what a send holds across its writes to
    /// the faces, each face's place taken under it, and the read's own writes take before the
    /// face's place.
    SendLock,
    /// A face's send place (`FacePlace`): what a send holds, and the read lends in its step.
    SendPlace,
    /// The session's state lock.
    Session,
}

/// How many ranks [`HoldRank`] has.
#[cfg(all(debug_assertions, feature = "std"))]
const RANKS: usize = 5;

/// How many holds of each rank the calling thread is inside, by the rank's place in
/// [`HoldRank`]: what the lockset check's report names a failed take's holders by, which a build
/// without a runtime makes none of.
#[cfg(all(debug_assertions, feature = "std", feature = "runtime"))]
pub(crate) fn ranks_held() -> [usize; RANKS] {
    ranks_held::HELD.with(core::cell::Cell::get)
}

/// The mark of a hold of a lock of a [`HoldRank`] on the calling thread, from its making to its
/// drop, on return and on unwind alike. Each names what is held, so whose it is can be told
/// ([`Self::each_lock_held`]); [`NoFaceWait`] alone names none. Kept in a debug build on `std`'s
/// thread-locals (`std`); every other build keeps nothing, checks nothing and reads that none is held.
#[must_use = "the mark records the hold only while it is kept"]
pub struct RankHeld {
    #[cfg(all(debug_assertions, feature = "std"))]
    rank: Option<HoldRank>,
    /// What is held, for the lockset check (`crate::lockset`).
    #[cfg(all(debug_assertions, feature = "std"))]
    named: Named,
}

/// What a [`RankHeld`] names, by address.
#[cfg(all(debug_assertions, feature = "std"))]
#[derive(Clone, Copy)]
enum Named {
    /// Nothing.
    Nothing,
    /// A lock taken, which keeps the values taken under it.
    Lock(usize),
    /// A cell lent with its lock not taken, which keeps no value.
    Lent(usize),
}

/// How many holds of each rank the calling thread is inside, by the rank's place in
/// [`HoldRank`]: one inside another is two.
#[cfg(all(debug_assertions, feature = "std"))]
mod ranks_held {
    extern crate std;

    std::thread_local! {
        pub(super) static HELD: core::cell::Cell<[usize; super::RANKS]> =
            const { core::cell::Cell::new([0; super::RANKS]) };
    }
}

/// Where `value` lies.
#[cfg(all(debug_assertions, feature = "std"))]
fn address<T: ?Sized>(value: &T) -> usize {
    core::ptr::from_ref(value).cast::<u8>() as usize
}

impl RankHeld {
    /// Fail a debug build that is to wait for a lock of `rank` while the calling thread holds one of a
    /// later rank, whose holder may be the one the wait is for.
    #[inline]
    pub fn check_wait(rank: HoldRank) {
        debug_assert!(
            !Self::later_held(rank),
            "a lock is waited on under a lock of a later rank: {rank:?}"
        );
    }

    /// The mark of a take of `lock`, of `rank`, that waits for its holder, made before the take,
    /// which is checked as [`Self::check_wait`] says.
    #[inline]
    pub fn waited<T: ?Sized>(rank: HoldRank, lock: &T) -> Self {
        Self::check_wait(rank);
        Self::tried(rank, lock)
    }

    /// The mark of a take of `lock`, of `rank`, that waited for nothing, made once the try found it
    /// free: checked against nothing, as a try closes no cycle, and counted for the waits made
    /// under it.
    #[inline]
    pub fn tried<T: ?Sized>(rank: HoldRank, lock: &T) -> Self {
        #[cfg(all(debug_assertions, feature = "std"))]
        {
            let at = address(lock);
            crate::lockset::enter(at);
            Self::of(rank, Named::Lock(at))
        }
        #[cfg(not(all(debug_assertions, feature = "std")))]
        {
            let _ = lock;
            Self::of(rank)
        }
    }

    /// The mark of a lend of `cell`, whose lock is of `rank` and is not taken: the caller's own guard
    /// keeps every other holder out. Counted as [`Self::tried`] counts a take; the lockset check asks
    /// that guard, and not this mark, of every value taken meanwhile.
    #[inline]
    pub fn lent<T: ?Sized>(rank: HoldRank, cell: &T) -> Self {
        #[cfg(all(debug_assertions, feature = "std"))]
        {
            let at = address(cell);
            crate::lockset::enter_lent(at);
            Self::of(rank, Named::Lent(at))
        }
        #[cfg(not(all(debug_assertions, feature = "std")))]
        {
            let _ = cell;
            Self::of(rank)
        }
    }

    /// A mark of `rank` that names `named`, counted for the waits made under it.
    #[inline]
    fn of(rank: HoldRank, #[cfg(all(debug_assertions, feature = "std"))] named: Named) -> Self {
        #[cfg(all(debug_assertions, feature = "std"))]
        {
            ranks_held::HELD.with(|held| {
                let mut counts = held.get();
                if let Some(count) = counts.get_mut(rank as usize) {
                    *count = count.saturating_add(1);
                }
                held.set(counts);
            });
            Self {
                rank: Some(rank),
                named,
            }
        }
        #[cfg(not(all(debug_assertions, feature = "std")))]
        {
            let _ = rank;
            Self {}
        }
    }

    /// The mark of a hold that marks nothing: a take of a lock whose take never waits, which no
    /// cycle of waits can pass through.
    #[inline]
    pub const fn none() -> Self {
        Self {
            #[cfg(all(debug_assertions, feature = "std"))]
            rank: None,
            #[cfg(all(debug_assertions, feature = "std"))]
            named: Named::Nothing,
        }
    }

    /// Fail a debug build where the calling thread takes a face's place holding neither the
    /// session's send lock nor the session's lock, in a form whose faces share the send lock. An
    /// operation there holds both as it tries a face's place, and what it finds held it cannot
    /// write: a hold apart from both locks, however short, is one it may meet.
    #[inline]
    pub fn check_place_under_send_lock() {
        #[cfg(all(debug_assertions, feature = "std"))]
        ranks_held::HELD.with(|held| {
            let held = held.get();
            let holds = |rank: HoldRank| held.get(rank as usize).is_some_and(|&count| count != 0);
            assert!(
                holds(HoldRank::SendLock) || holds(HoldRank::Session),
                "a face's place is taken under neither the session's send lock nor its lock"
            );
        });
    }

    /// Whether the calling thread holds a lock of a rank later than `rank`, as far as the marks
    /// say: never in a build that keeps none.
    #[inline]
    pub fn later_held(rank: HoldRank) -> bool {
        #[cfg(all(debug_assertions, feature = "std"))]
        {
            ranks_held::HELD.with(|held| {
                held.get()
                    .iter()
                    .skip((rank as usize).saturating_add(1))
                    .any(|&count| count != 0)
            })
        }
        #[cfg(not(all(debug_assertions, feature = "std")))]
        {
            let _ = rank;
            false
        }
    }
}

/// What the calls of two sessions that one thread makes inside one another are checked by: a build
/// that ships keeps no marks and has none of this.
#[cfg(all(debug_assertions, feature = "std", feature = "runtime"))]
impl RankHeld {
    /// Hand `each` where every lock the calling thread holds and every cell it was lent lies: whether
    /// every mark names one. Whose hold a mark of none is of ([`NoFaceWait`]) cannot be told.
    pub fn each_lock_held(mut each: impl FnMut(usize)) -> bool {
        let mut named = 0_usize;
        for lock in crate::lockset::held().iter() {
            named = named.saturating_add(1);
            each(lock);
        }
        ranks_held().iter().sum::<usize>() == named
    }

    /// Run `f` as the step of another thread: with none of the calling thread's marks, which are
    /// put back once it returns or unwinds. For a test's world that steps one session inside a wait
    /// of another's, on the one thread of both, where a program's threads step them: the locks the
    /// outer call holds are none the inner step waits for. What `f` takes itself is marked and
    /// checked as on any thread. The caller answers for the locks held being none of the stepped
    /// session's ([`Self::each_lock_held`]).
    pub fn on_another_thread<R>(f: impl FnOnce() -> R) -> R {
        let _aside = MarksAside::set();
        f()
    }
}

/// The marks of the calling thread set aside ([`RankHeld::on_another_thread`]), put back as this
/// drops.
#[cfg(all(debug_assertions, feature = "std", feature = "runtime"))]
struct MarksAside {
    ranks: [usize; RANKS],
    named: crate::lockset::Marks,
}

#[cfg(all(debug_assertions, feature = "std", feature = "runtime"))]
impl MarksAside {
    fn set() -> Self {
        Self {
            ranks: ranks_held::HELD.with(|held| held.replace([0; RANKS])),
            named: crate::lockset::exchange(crate::lockset::Marks::new()),
        }
    }
}

#[cfg(all(debug_assertions, feature = "std", feature = "runtime"))]
impl Drop for MarksAside {
    fn drop(&mut self) {
        ranks_held::HELD.with(|held| held.set(self.ranks));
        let own = core::mem::replace(&mut self.named, crate::lockset::Marks::new());
        let _ = crate::lockset::exchange(own);
    }
}

#[cfg(all(debug_assertions, feature = "std"))]
impl Drop for RankHeld {
    fn drop(&mut self) {
        match self.named {
            Named::Nothing => {}
            Named::Lock(at) => crate::lockset::leave(at),
            Named::Lent(at) => crate::lockset::leave_lent(at),
        }
        let Some(rank) = self.rank else {
            return;
        };
        ranks_held::HELD.with(|held| {
            let mut counts = held.get();
            if let Some(count) = counts.get_mut(rank as usize) {
                *count = count.saturating_sub(1);
            }
            held.set(counts);
        });
    }
}

/// The mark of a wait on a face's place of kind `K` ([`HoldRank::SendPlace`]): none for a place
/// whose take never waits ([`FacePlace::WAITS`]). A debug build fails at once, before the wait, the
/// thread that holds the place already: it would wait on itself.
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
#[inline(always)]
fn place_waited<K: LockKind, T: ?Sized>(place: &T) -> RankHeld {
    if <K::PlaceLock as wz_host_sync::RawMutex>::WAITS {
        #[cfg(all(debug_assertions, feature = "std"))]
        assert!(
            !crate::lockset::holds(address(place)),
            "a face's place is waited on by the thread that holds it"
        );
        RankHeld::waited(HoldRank::SendPlace, place)
    } else {
        RankHeld::none()
    }
}

/// The mark of a try of a face's place of kind `K` that found it free, as [`place_waited`].
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
#[inline(always)]
fn place_tried<K: LockKind, T: ?Sized>(place: &T) -> RankHeld {
    if <K::PlaceLock as wz_host_sync::RawMutex>::WAITS {
        RankHeld::tried(HoldRank::SendPlace, place)
    } else {
        RankHeld::none()
    }
}

/// The mark of a hold on the calling thread under which no face's place is waited on, from
/// [`Self::enter`] to drop, on return and on unwind alike: a mark of the session's rank
/// ([`HoldRank::Session`]) for a hold that is not the session's lock, such as a test's own hold
/// of a face's place, under which a wait on that place would wait on itself.
#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
#[must_use = "the mark bars a wait on a face only while it is held"]
pub struct NoFaceWait {
    _held: RankHeld,
}

#[cfg(all(
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
impl NoFaceWait {
    /// Mark the calling thread as holding a lock under which no face is waited on.
    #[inline]
    pub fn enter() -> Self {
        Self {
            _held: RankHeld::of(
                HoldRank::Session,
                #[cfg(all(debug_assertions, feature = "std"))]
                Named::Nothing,
            ),
        }
    }
}

/// MCU-profile reader-writer lock alias (R311w option (a)).
///
/// Aliased to the same `critical_section::Mutex<RefCell<T>>` as
/// [`Mutex`] — see module doc on why the shared-read semantic
/// collapses on a single-core, interrupt-driven profile. The
/// trait-level bound difference (`T: Send + Sync` for `RwLock` vs
/// `T: Send` for `Mutex`) is preserved at the call-site contract;
/// the alias body is the same primitive.
pub type RwLock<T> = Mutex<T>;

#[cfg(all(test, feature = "runtime"))]
pub(crate) mod tests {
    use super::{Confined, ConfinedOwner, LockKind};

    /// The owner of the values the tests below make: each test's one thread is the only one that
    /// reaches them.
    pub(crate) struct TestOwner;

    // SAFETY: a value of a `Confined<TestOwner>` runtime is made and reached by one test's thread
    // alone and never handed to another.
    unsafe impl ConfinedOwner for TestOwner {
        #[cfg(feature = "session-unicast")]
        type PlaceLock = wz_host_sync::Flag;
        #[cfg(feature = "session-unicast")]
        type Holders = super::HeldByOneTask;
    }

    type Held = Confined<TestOwner>;

    /// Where one thread at a time reaches every value, a value of a lock of its own is held as
    /// the owner holds the rest, with no lock and no flag beside it. Turned
    /// red by one task's holders giving such a value a lock or a cell of its own
    /// (`HeldByOneTask::OwnLock`), which a build of one thread pays for in bytes and steps.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn one_tasks_value_of_its_own_lock_is_held_as_the_owner_holds_the_rest() {
        fn same<T>(_: core::marker::PhantomData<T>, _: core::marker::PhantomData<T>) {}
        same(
            core::marker::PhantomData::<<Held as LockKind>::OwnLock<u32>>,
            core::marker::PhantomData::<super::OwnerHeld<u32, TestOwner>>,
        );
        let own = Held::own_lock(1_u32);
        Held::with_own(&own, |value| *value += 1);
        assert_eq!(Held::with_own(&own, |value| *value), 2);
    }

    /// A kind whose links' parts are the lent tables' is the kind it wraps in all else, and its
    /// links' cells come of a lent table alone: none is made while no table is lent. Turned red by
    /// an item of `LinksLent` that is not the wrapped kind's, or a cell its source makes of the
    /// heap.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[test]
    fn a_kind_whose_links_parts_are_the_lent_tables_is_its_kind_in_all_else() {
        use crate::link_cells::{CellRc, CountKind};
        type Lent = super::LinksLent<Held>;
        type Count = <Lent as LockKind>::LinkCount;
        let value = Lent::wrap(1u32);
        assert_eq!(
            Lent::with(&value, |held| {
                *held += 1;
                *held
            }),
            2
        );
        assert_eq!(Lent::try_with(&value, |held| *held), Some(2));
        let _: core::marker::PhantomData<<Held as LockKind>::PlaceLock> =
            core::marker::PhantomData::<<Lent as LockKind>::PlaceLock>;
        let unlent: <Count as CountKind>::Cells = Default::default();
        assert!(
            matches!(CellRc::<u32, Count>::in_cells_of(&unlent, 7), Err(7)),
            "no cell of the heap while no table is lent"
        );
    }

    /// Each closure runs on the value and sees what the one before it left, and two values nest,
    /// one inside the other's hold.
    #[test]
    fn a_value_its_owner_holds_runs_each_closure_on_it() {
        let value = Held::wrap(1u32);
        assert_eq!(
            Held::with(&value, |held| {
                *held += 1;
                *held
            }),
            2
        );
        let other = Held::wrap(10u32);
        assert_eq!(
            Held::with(&value, |first| Held::with(&other, |second| *first
                + *second)),
            12
        );
        assert_eq!(
            Held::try_with(&value, |held| *held),
            Some(2),
            "the nested hold left the value, and a try outside every hold of it runs"
        );
        for wait in [false, true] {
            assert_eq!(
                Held::take(&value, wait, |held| *held),
                Some(2),
                "wait {wait}"
            );
        }
    }

    /// A runtime whose values an engine confines to its lock reaches a link's halves by
    /// references that count nothing, the halves lying beside the actions in their cell, while the
    /// runtime of the heap profile's kind counts each half in a cell of its own, which it can make
    /// of a value. Turned red by a confined runtime whose `SessionRuntime::Shared` counts, or a
    /// heap runtime whose halves are not counted.
    #[cfg(all(feature = "session-unicast", not(feature = "session-slot")))]
    #[test]
    fn a_confined_runtime_places_a_links_halves_and_the_heap_profile_counts_them() {
        use crate::link_cells::{CellRc, OneTask};
        use wz_session_core::link::{BoxedLinkDriver, SessionRuntime, ShareValues};
        use wz_session_core::placed::PlacedRef;

        struct Still;

        impl crate::ClockSource for Still {
            fn now_us(&self) -> u64 {
                0
            }
        }

        type Placing = crate::CoopRuntime<Still, dyn BoxedLinkDriver, Held>;
        type Counting = crate::CoopRuntime<Still, dyn BoxedLinkDriver, super::Shared>;
        let _: core::marker::PhantomData<PlacedRef<u32>> =
            core::marker::PhantomData::<<Placing as SessionRuntime>::Shared<u32>>;
        let shared: CellRc<u32, OneTask> =
            <Counting as ShareValues>::share(7).expect("the heap has room");
        let other = shared.clone();
        assert_eq!((*other, CellRc::handles(&shared)), (7, 2));
    }

    /// A debug build fails a value taken inside its own hold, where a lock would wait on itself.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "taken again inside its own hold")]
    fn a_debug_build_fails_a_value_taken_inside_its_own_hold() {
        let value = Held::wrap(0u8);
        Held::with(&value, |_| Held::with(&value, |_| ()));
    }

    /// A hold that unwound leaves the value free for the next one.
    #[cfg(debug_assertions)]
    #[test]
    fn a_hold_that_unwound_leaves_the_value_free() {
        extern crate std;
        let value = Held::wrap(3u8);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Held::with(&value, |held| {
                if *held == 3 {
                    panic!("inside the hold");
                }
            });
        }));
        assert!(unwound.is_err());
        assert_eq!(Held::with(&value, |held| *held), 3);
    }
}

/// The tests of the profile's lock on a host, whose threads the model checker schedules.
#[cfg(all(test, feature = "runtime", feature = "model"))]
mod host_profile_lock_searches {
    extern crate std;

    use wz_host_sync::model::{check, scope};
    use wz_host_sync::Parker;

    use super::{LockKind, Shared};

    /// A wait inside one value's lock stops what uses that value and nothing else: a thread that
    /// holds one value (as a session does through a write that waits for its peer to read) does
    /// not keep another thread from a second value or from the runtime's critical section. Turned
    /// red by a host's profile lock that is the process's section, under which the second thread
    /// waits for the first and the first for it: two sessions of one program each waiting on the
    /// other, a deadlock to the search.
    #[test]
    fn a_wait_inside_one_value_does_not_stop_another_value_or_the_section() {
        check(|| {
            let (held, other) = (Shared::wrap(0u32), Shared::wrap(0u32));
            let (inside, release) = (Parker::new(), Parker::new());
            scope(|threads| {
                threads.spawn(|| {
                    Shared::with(&held, |value| {
                        *value += 1;
                        inside.unpark();
                        release.park();
                    });
                });
                inside.park();
                Shared::with(&other, |value| *value += 1);
                assert_eq!(crate::cs::with(|_| Shared::with(&other, |value| *value)), 1);
                release.unpark();
            });
            assert_eq!(Shared::with(&held, |value| *value), 1);
        });
    }

    /// A value tried while another thread holds it answers `None` at once and runs nothing; once
    /// the holder lets go it is taken and the closure runs. A value this thread already holds is
    /// held too: the lock is not reentrant. Turned red by a try that waits for the holder, which
    /// waits for the thread that tries, or one that runs under a held value.
    #[test]
    fn a_held_value_is_tried_without_waiting() {
        check(|| {
            let held = Shared::wrap(0u32);
            let (inside, release) = (Parker::new(), Parker::new());
            scope(|threads| {
                threads.spawn(|| {
                    Shared::with(&held, |value| {
                        *value += 1;
                        inside.unpark();
                        release.park();
                    });
                });
                inside.park();
                let mut ran = false;
                let tried = Shared::try_with(&held, |value| {
                    ran = true;
                    *value
                });
                assert_eq!(tried, None);
                assert!(!ran, "nothing ran under a value another thread holds");
                release.unpark();
            });
            assert_eq!(Shared::try_with(&held, |value| *value), Some(1));
            assert_eq!(
                Shared::with(&held, |_| Shared::try_with(&held, |value| *value)),
                None,
                "a value this thread holds is held"
            );
        });
    }

    /// A take that waits runs behind the hold of another thread and finds what it wrote, and lets
    /// the value go after. Turned red by a take that tries where it is asked to wait, which some
    /// schedule answers `None`.
    #[test]
    fn a_take_that_waits_runs_behind_the_holder() {
        check(|| {
            let held = Shared::wrap(0u32);
            let (inside, release) = (Parker::new(), Parker::new());
            scope(|threads| {
                threads.spawn(|| {
                    Shared::with(&held, |value| {
                        inside.unpark();
                        release.park();
                        *value += 1;
                    });
                });
                inside.park();
                release.unpark();
                assert_eq!(Shared::take(&held, true, |value| *value), Some(1));
            });
            assert_eq!(Shared::take(&held, false, |value| *value), Some(1));
        });
    }

    /// A value's lock is let go when the closure inside it unwinds, as when it returns: a try on
    /// this thread finds it free, with what the closure wrote before it unwound, and another
    /// thread takes it after. Turned red by a hold whose release is skipped by the unwind, after
    /// which the try answers `None` and the other thread never takes the value.
    #[test]
    fn a_value_is_let_go_when_its_closure_unwinds() {
        check(|| {
            let cell = Shared::wrap(0u32);
            let unwound = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
                Shared::with(&cell, |value| {
                    *value = 1;
                    panic!("inside the value");
                })
            }));
            assert!(unwound.is_err(), "CONTROL: the closure did unwind");
            assert_eq!(
                Shared::try_with(&cell, |value| *value),
                Some(1),
                "the value is free again, with what the closure wrote"
            );
            let other = scope(|threads| {
                threads
                    .spawn(|| {
                        Shared::with(&cell, |value| {
                            *value += 1;
                            *value
                        })
                    })
                    .join()
            });
            assert_eq!(other, 2);
        });
    }
}

#[cfg(all(
    test,
    any(unix, windows),
    feature = "session-unicast",
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
mod held_by_threads_tests {
    use super::{Confined, ConfinedOwner, HeldByThreads, LockKind};

    /// The owner of a session several threads drive, each face's holders reaching its values.
    pub(super) enum ThreadsOwner {}

    // SAFETY: the tests below take no value lent in this kind from two threads: their threads
    // write the holders' atomics and the value of a lock of its own, and a face's parts moved whole.
    unsafe impl ConfinedOwner for ThreadsOwner {
        type PlaceLock = wz_host_sync::HostLock;
        type Holders = HeldByThreads;
    }

    pub(super) type Kind = Confined<ThreadsOwner>;

    /// What the faces of a session of several threads share is counted as an `Arc`'s is, and a
    /// face's own link handles are counted for one task, their cells given back to tables of
    /// atomic flags. Turned red by a kind that counts the shared handles for one task, or a link's
    /// handles atomically.
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn a_session_of_several_threads_counts_shared_handles_atomically() {
        use crate::link_cells::{Atomic, CellRc, OneFace};
        let handle: CellRc<u32, <Kind as LockKind>::SharedCount> =
            CellRc::<u32, Atomic>::try_on_heap(5).expect("the heap has room");
        assert_eq!(*handle, 5);
        let link: CellRc<u32, <Kind as LockKind>::LinkCount> =
            CellRc::<u32, OneFace>::try_on_heap(6).expect("the heap has room");
        assert_eq!(*link, 6);
    }

    /// What a session of several threads holds crosses threads. Turned red by a kind whose flag,
    /// word or local is a cell, which is not `Sync`.
    #[test]
    fn what_several_threads_hold_crosses_threads() {
        fn crosses<T: Send + Sync>() {}
        crosses::<<Kind as LockKind>::Flag>();
        crosses::<<Kind as LockKind>::Word>();
        crosses::<<Kind as LockKind>::Local<u32>>();
        crosses::<<Kind as LockKind>::Mutex<u32>>();
    }

    /// What a session runtime of several threads shares between a link's parts is a handle of
    /// the link's face, held with the face's parts and moved with them whole, so the parts' clones
    /// keep one count; a link's actions reach their halves by references that count nothing, the
    /// halves lying beside them; the session's entropy, which every face draws from, is counted as
    /// an `Arc`'s is. Turned red by a link's handles not counted as [`LockKind::LinkCount`], by a
    /// runtime whose `SessionRuntime::Shared` counts, or whose entropy is not counted across
    /// threads (`session_runtime`).
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn a_runtime_of_several_threads_shares_a_links_parts_within_its_face() {
        use crate::link_cells::{Atomic, CellRc, OneFace};
        use wz_session_core::link::{BoxedLinkDriver, SessionRuntime};
        use wz_session_core::placed::PlacedRef;

        struct Still;

        impl crate::ClockSource for Still {
            fn now_us(&self) -> u64 {
                0
            }
        }

        /// A link's two parts that share one value.
        struct Halves(CellRc<u32, OneFace>, CellRc<u32, OneFace>);

        type Runtime = crate::CoopRuntime<Still, dyn BoxedLinkDriver, Kind>;
        let shared: CellRc<u32, <Kind as LockKind>::LinkCount> =
            CellRc::<u32, OneFace>::try_on_heap(7).expect("the heap has room");
        let halves = Halves(shared.clone(), shared);
        assert_eq!((*halves.0, CellRc::handles(&halves.1)), (7, 2));
        fn crosses<T: Send + Sync>() {}
        crosses::<<Runtime as SessionRuntime>::EntropyDraw>();
        let _: core::marker::PhantomData<crate::session_runtime::SessionEntropy<Atomic>> =
            core::marker::PhantomData::<<Runtime as SessionRuntime>::EntropyDraw>;
        let _: core::marker::PhantomData<PlacedRef<u32>> =
            core::marker::PhantomData::<<Runtime as SessionRuntime>::Shared<u32>>;
    }

    /// The kind's values under the threads that reach them at once, every schedule of them run by
    /// the model checker.
    #[cfg(feature = "model")]
    mod searches {
        extern crate std;

        use super::*;
        use wz_host_sync::model::{check, scope};
        use wz_session_core::runtime_cell::{FlagCell, WordCell};

        /// A publish's leg counts into a value of a lock of its own (a transport's stats partition)
        /// holding the face's send place while the read task, holding none of it, counts into the
        /// same value: the value's own lock keeps the two threads apart and every count is kept.
        /// Turned red by such a value held as the owner holds the rest (`HeldByThreads::OwnLock`
        /// `OwnerHeld`): the lockset check fails the second thread's take.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_leg_is_written_while_the_reader_reads_the_same_link() {
            use super::super::FacePlace;
            check(|| {
                let place = FacePlace::<Kind, u64>::empty();
                place.hold(0);
                let partition = Kind::own_lock(0_u64);
                scope(|threads| {
                    threads.spawn(|| {
                        for _ in 0..2 {
                            place.lend(|legs| {
                                *legs += 1;
                                Kind::with_own(&partition, |counts| *counts += 1);
                            });
                        }
                    });
                    threads.spawn(|| {
                        for _ in 0..2 {
                            Kind::with_own(&partition, |counts| *counts += 1);
                        }
                    });
                });
                assert_eq!(Kind::with_own(&partition, |counts| *counts), 4);
                assert_eq!(place.lend(|legs| *legs), Some(2));
            });
        }

        /// A transmit conduit keeps no lock of its own: a publish's leg and the read's own send (a
        /// KeepAlive) each write it under the face's send place, the one lock both hold, and the
        /// lockset check passes both; a write made holding none of it fails the check at once.
        /// Turned red by a check that fails a write under the place, or passes one under none.
        #[cfg(all(debug_assertions, feature = "std", feature = "runtime"))]
        #[test]
        fn a_conduit_written_under_the_faces_place_alone_passes_the_lockset_check() {
            use super::super::FacePlace;
            use std::panic::{catch_unwind, AssertUnwindSafe};
            check(|| {
                let place = FacePlace::<Kind, u64>::empty();
                place.hold(0);
                let conduit = Kind::wrap(0_u64);
                let write = || {
                    Kind::with(&conduit, |frames| *frames += 1);
                };
                let taken = |take: &(dyn Fn() + Sync)| {
                    scope(|threads| {
                        threads
                            .spawn(|| catch_unwind(AssertUnwindSafe(take)).is_ok())
                            .join()
                    })
                };
                assert!(
                    taken(&|| {
                        place.lend(|_| write());
                    }),
                    "a leg's write under the face's place"
                );
                assert!(
                    taken(&|| {
                        place.lend(|_| write());
                    }),
                    "the read's write under the face's place"
                );
                assert_eq!(
                    place.lend(|_| Kind::with(&conduit, |frames| *frames)),
                    Some(2)
                );
                assert!(
                    !taken(&write),
                    "CONTROL: a write a third thread makes under no place"
                );
            });
        }

        /// A value of a lock of its own is outside the lockset check: two threads take it under no
        /// lock of the session's, one after the other, and neither take fails, where a value the
        /// kind lends without a lock fails the second thread's take. Turned red by a value of its
        /// own lock held as the owner holds the rest (`OwnerHeld`), which the check reads as any
        /// other.
        #[cfg(all(debug_assertions, feature = "std"))]
        #[test]
        fn a_value_of_its_own_lock_is_no_value_of_the_lockset_check() {
            use std::panic::{catch_unwind, AssertUnwindSafe};
            check(|| {
                let own = Kind::own_lock(0_u32);
                let lent = Kind::wrap(0_u32);
                Kind::with_own(&own, |count| *count += 1);
                Kind::with(&lent, |count| *count += 1);
                let taken = |take: &(dyn Fn() + Sync)| {
                    scope(|threads| {
                        threads
                            .spawn(|| catch_unwind(AssertUnwindSafe(take)).is_ok())
                            .join()
                    })
                };
                assert!(
                    taken(&|| Kind::with_own(&own, |count| *count += 1)),
                    "a value of its own lock taken by a second thread"
                );
                assert!(
                    !taken(&|| Kind::with(&lent, |count| *count += 1)),
                    "CONTROL: a lent value a second thread takes under no lock"
                );
                assert_eq!(Kind::with_own(&own, |count| *count), 2);
            });
        }

        /// A value reached one holder at a time, a flag and a word written by two threads at once
        /// keep every write. Turned red by a kind whose word or local loses one of two writes that
        /// meet.
        #[test]
        fn what_several_threads_hold_keeps_every_write() {
            use core::sync::atomic::Ordering;
            check(|| {
                let local = Kind::new_local(0u32);
                let word = <<Kind as LockKind>::Word as WordCell>::new(0);
                let flag = <<Kind as LockKind>::Flag as FlagCell>::new(false);
                scope(|threads| {
                    for _ in 0..2 {
                        threads.spawn(|| {
                            for _ in 0..2 {
                                Kind::with_local(&local, |count| *count += 1)
                                    .expect("no access is made inside another");
                                word.fetch_add(1, Ordering::Relaxed);
                            }
                            flag.store(true, Ordering::Release);
                        });
                    }
                });
                assert_eq!(Kind::with_local(&local, |count| *count), Ok(4));
                assert_eq!(word.load(Ordering::Relaxed), 4);
                assert!(flag.load(Ordering::Acquire));
            });
        }
    }
}

/// A value of its own lock taken by two threads at once, read by the interpreter alone (the
/// `miri` lane), which runs its threads one at a time by a seeded order and tells an access two of
/// them make with nothing between them: a fact of the memory the model checker, whose runs pass
/// from thread to thread through a lock, cannot see. Clippy compiles it too, so it is kept.
#[cfg(all(
    test,
    any(unix, windows),
    feature = "alloc",
    feature = "session-unicast",
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
#[cfg(any(miri, clippy))]
mod held_by_threads_interpreted {
    extern crate std;

    use super::held_by_threads_tests::Kind;
    use super::{FacePlace, LockKind};

    /// A publish's leg and the read task count into one value of a lock of its own (a transport's
    /// stats partition), the leg under the face's place and the reader under none: every count is
    /// kept, and the interpreter reads no race. Turned red by such a value held as the owner holds
    /// the rest (`HeldByThreads::OwnLock` `OwnerHeld`), whose two writes are a race.
    #[test]
    fn a_leg_and_the_reader_count_into_one_value_of_its_own_lock() {
        const SENDS: u64 = 8;
        let place = FacePlace::<Kind, u64>::empty();
        place.hold(0);
        let partition = Kind::own_lock(0_u64);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..SENDS {
                    place.lend(|legs| {
                        *legs += 1;
                        Kind::with_own(&partition, |counts| *counts += 1);
                    });
                }
            });
            scope.spawn(|| {
                for _ in 0..SENDS {
                    Kind::with_own(&partition, |counts| *counts += 1);
                }
            });
        });
        assert_eq!(Kind::with_own(&partition, |counts| *counts), 2 * SENDS);
        assert_eq!(place.lend(|legs| *legs), Some(SENDS));
    }
}

#[cfg(all(
    test,
    feature = "runtime",
    feature = "session-unicast",
    any(feature = "alloc", feature = "session-slot")
))]
mod face_place_tests {
    use super::tests::TestOwner;
    use super::{Confined, FacePlace, Lend};
    use wz_session_core::transport_place::TransportPlace;

    type Place = FacePlace<Confined<TestOwner>, u32>;

    /// A debug build fails the wait of a thread on a face's place it holds, before the wait, and
    /// the place is free once the hold unwound; a try inside the hold finds it held. The CONTROL is
    /// a wait on another place inside the same hold. Turned red by a wait that goes on to the lock,
    /// where the thread waits on itself for ever (`place_waited`).
    #[cfg(all(any(unix, windows), debug_assertions, feature = "std"))]
    #[test]
    fn a_debug_build_fails_a_wait_on_a_place_its_own_thread_holds() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        extern crate std;
        let place = FacePlace::<super::Shared, u32>::empty();
        let other = FacePlace::<super::Shared, u32>::empty();
        place.hold(1);
        other.hold(2);
        let inside = catch_unwind(AssertUnwindSafe(|| {
            place.lend(|_| {
                assert_eq!(place.try_lend(|value| *value), Lend::Held);
                assert_eq!(other.lend(|value| *value), Some(2), "CONTROL");
                place.lend(|value| *value)
            })
        }));
        let why = inside.expect_err("the wait fails");
        assert_eq!(
            why.downcast_ref::<&str>().copied(),
            Some("a face's place is waited on by the thread that holds it")
        );
        assert_eq!(place.lend(|value| *value), Some(1), "free once unwound");
    }

    /// A face whose lend can wait is tried, and not waited on, while the calling thread holds a
    /// mark that bars a wait on a face, one nested in another as well; a kind whose lend never
    /// waits is lent under it, and a mark dropped or unwound bars nothing after. Turned red by a
    /// wait the mark does not fail (`FacePlace::lend`'s check), a try it fails, or a mark left set
    /// once it is gone, which would fail every later wait on a face on the thread.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_face_is_tried_and_not_waited_on_under_a_mark_that_bars_it() {
        extern crate std;
        use super::NoFaceWait;
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let marked = cfg!(all(debug_assertions, feature = "std"));
        let waits = FacePlace::<super::Shared, u32>::empty();
        let confined = Place::empty();
        waits.hold(1);
        confined.hold(2);
        assert_eq!(waits.lend(|transport| *transport), Some(1));
        {
            let _bar = NoFaceWait::enter();
            assert_eq!(waits.try_lend(|transport| *transport), Lend::Lent(1));
            assert_eq!(
                confined.lend(|transport| *transport),
                Some(2),
                "a lend that never waits runs under the mark"
            );
            let waited = catch_unwind(AssertUnwindSafe(|| waits.lend(|transport| *transport)));
            assert_eq!(waited.is_err(), marked, "a wait under the mark");
            drop(NoFaceWait::enter());
            let again = catch_unwind(AssertUnwindSafe(|| waits.lend(|transport| *transport)));
            assert_eq!(
                again.is_err(),
                marked,
                "an inner mark's drop leaves the outer one"
            );
        }
        assert_eq!(
            waits.lend(|transport| *transport),
            Some(1),
            "a dropped mark"
        );
        let unwound = catch_unwind(|| {
            let _bar = NoFaceWait::enter();
            panic!("under the mark");
        });
        assert!(unwound.is_err());
        assert_eq!(
            waits.lend(|transport| *transport),
            Some(1),
            "a mark that unwound bars nothing"
        );
    }

    /// Each rank is waited on under its own rank and the ones before it and not under a later one,
    /// where a try is made under any, and a mark dropped bars nothing after. Turned red by a check
    /// that reads the ranks the other way round, one that fails a try, or a mark left counted once
    /// it is gone.
    #[test]
    fn a_lock_is_waited_on_under_its_own_rank_and_earlier_ones_alone() {
        extern crate std;
        use super::{HoldRank, RankHeld};
        use std::panic::catch_unwind;
        let marked = cfg!(all(debug_assertions, feature = "std"));
        let ranks = [
            HoldRank::Seat,
            HoldRank::ReadSlot,
            HoldRank::SendLock,
            HoldRank::SendPlace,
            HoldRank::Session,
        ];
        let lock = 0_u8;
        for (at, &held) in ranks.iter().enumerate() {
            let _held = RankHeld::waited(held, &lock);
            assert_eq!(RankHeld::later_held(HoldRank::Seat), marked && at > 0);
            for (other_at, &other) in ranks.iter().enumerate() {
                let waited = catch_unwind(|| drop(RankHeld::waited(other, &lock)));
                assert_eq!(
                    waited.is_err(),
                    marked && other_at < at,
                    "{other:?} waited on under {held:?}"
                );
                drop(RankHeld::tried(other, &lock));
                drop(RankHeld::lent(other, &lock));
            }
        }
        for rank in ranks {
            assert!(
                catch_unwind(|| drop(RankHeld::waited(rank, &lock))).is_ok(),
                "{rank:?} waited on with every mark dropped"
            );
        }
    }

    /// A step run as another thread's (`RankHeld::on_another_thread`) waits on a lock the marks of
    /// its caller bar, and is failed by its own marks as any thread is; the caller's marks, ranks
    /// and locks both, stand again after a step that returned and after one that unwound. Turned
    /// red by a step that keeps its caller's marks, one whose own takes are not checked, or marks
    /// that are not put back.
    #[cfg(all(
        debug_assertions,
        feature = "std",
        feature = "runtime",
        feature = "session-unicast"
    ))]
    #[test]
    fn a_step_run_as_another_threads_is_checked_by_its_own_marks_alone() {
        extern crate std;
        use super::{HoldRank, NoFaceWait, RankHeld};
        use std::panic::catch_unwind;
        let (outer, inner, place) = (0_u8, 0_u16, 0_u32);
        let outer_at = core::ptr::from_ref(&outer) as usize;
        let _held = RankHeld::waited(HoldRank::Session, &outer);
        let held = || {
            let mut locks = std::vec::Vec::new();
            let named = RankHeld::each_lock_held(|at| locks.push(at));
            (locks, named)
        };
        let stands = || {
            assert_eq!(held(), (std::vec![outer_at], true));
            assert!(RankHeld::later_held(HoldRank::SendPlace));
        };
        stands();
        RankHeld::on_another_thread(|| {
            assert_eq!(held(), (std::vec::Vec::new(), true));
            drop(RankHeld::waited(HoldRank::SendPlace, &place));
        });
        stands();
        let against_its_own = catch_unwind(|| {
            RankHeld::on_another_thread(|| {
                let _own = RankHeld::waited(HoldRank::Session, &inner);
                drop(RankHeld::waited(HoldRank::SendPlace, &place));
            });
        });
        assert!(against_its_own.is_err(), "a place under its own session");
        stands();
        let _unnamed = NoFaceWait::enter();
        assert!(!held().1, "a mark that names no lock");
    }

    /// A place lends nothing before its link is up, lends what it holds after, and keeps what a
    /// lend did; taken out, it lends nothing again. Turned red by a lend that runs on an empty
    /// place, or a place that loses what a lend wrote.
    #[test]
    fn a_face_place_lends_what_it_holds_and_nothing_once_emptied() {
        let place = Place::empty();
        let mut ran = false;
        assert_eq!(place.lend(|_| ran = true), None);
        assert!(!ran, "no transport, no call");
        assert_eq!(place.try_lend(|_| ()), Lend::Empty);
        assert_eq!(place.hold(7), None, "the place held nothing before");
        // The session's policy lends a face through the place it keeps, the trait's lend.
        let mut kept = &place;
        assert_eq!(
            TransportPlace::lend(&mut kept, |transport| {
                *transport += 1;
                *transport
            }),
            Some(8)
        );
        assert_eq!(place.try_lend(|transport| *transport), Lend::Lent(8));
        assert_eq!(place.hold(1), Some(8), "a second link answers the first");
        assert_eq!(place.take(), Some(1));
        assert_eq!(place.try_lend(|_| ()), Lend::Empty);
    }

    /// A try on a confined face inside the face's own lend finds it held and runs nothing, as a
    /// handle that reaches the face from inside a read that holds it does; the lend that holds it
    /// keeps what it wrote. Turned red by a try of the place's flag that is answered while the
    /// flag is held (`Flag::try_lock`), a second `&mut` of the values.
    #[test]
    fn a_try_inside_a_confined_faces_own_lend_finds_it_held() {
        let place = Place::empty();
        place.hold(4);
        let inside = place.lend(|transport| {
            *transport += 1;
            place.try_lend(|transport| *transport)
        });
        assert_eq!(inside, Some(Lend::Held));
        assert_eq!(place.try_lend(|transport| *transport), Lend::Lent(5));
    }

    /// A try on a confined face inside a hold of its values (`FacePlace::hold_place`) finds it
    /// held and runs nothing, and lends it again once the hold drops, as once a lend that unwound
    /// is gone; what the hold wrote stays. Turned red by a hold that does not keep the place's
    /// lock (`PlaceHold`), a lock that a dropped hold or an unwound lend leaves held, or a try
    /// that lends the values a hold of the thread has.
    #[test]
    fn a_try_inside_a_confined_faces_hold_finds_it_held_until_it_drops() {
        extern crate std;
        let place = Place::empty();
        place.hold(6);
        {
            let mut held = place.hold_place();
            if let Some(value) = held.as_mut() {
                *value += 1;
            }
            assert_eq!(place.try_lend(|transport| *transport), Lend::Held);
        }
        assert_eq!(place.try_lend(|transport| *transport), Lend::Lent(7));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            place.lend(|transport| {
                if *transport == 7 {
                    panic!("inside the lend");
                }
            });
        }));
        assert!(unwound.is_err());
        assert_eq!(
            place.try_lend(|transport| *transport),
            Lend::Lent(7),
            "an unwound lend is not found"
        );
    }

    /// A place that holds nothing is held by a hold all the same, so a value put in under the hold
    /// is reached by no try until the hold drops, and then by the next. Turned red by a hold of an
    /// empty place that keeps no lock of it (`FacePlace::hold_place`), or one that leaves it held.
    #[test]
    fn a_hold_of_an_empty_confined_face_holds_it_for_what_is_put_in() {
        let place = Place::empty();
        {
            let mut held = place.hold_place();
            assert!(held.is_none(), "CONTROL: the place held nothing");
            *held = Some(2);
            assert_eq!(place.try_lend(|transport| *transport), Lend::Held);
        }
        assert_eq!(place.try_lend(|transport| *transport), Lend::Lent(2));
    }

    /// A face's place waits as its lock does: a confined owner's flag never waits, so a lend of
    /// it is marked as no wait, and the profile's place is the host's lock, which waits on a
    /// host. Turned red by a place over a lock other than its kind's (`LockKind::PlaceLock`).
    #[test]
    fn a_face_place_waits_as_the_lock_its_kind_names() {
        use wz_host_sync::RawMutex;
        assert_eq!(
            Place::WAITS,
            <wz_host_sync::Flag as RawMutex>::WAITS,
            "a confined owner's place is a flag"
        );
        assert_eq!(
            FacePlace::<super::Shared, u32>::WAITS,
            <wz_host_sync::HostLock as RawMutex>::WAITS,
            "the profile's place is the host's lock"
        );
    }

    /// A hold that does not wait holds an empty place empty, finds a confined face inside its own
    /// lend held, and holds a free one, which a try then finds held until the hold drops. Turned
    /// red by a try of the place's lock that is answered while the lock is held (a second `&mut`
    /// of the values), or a hold that keeps no lock of the place (`FacePlace::try_hold_place`).
    #[test]
    fn a_hold_that_does_not_wait_finds_a_confined_face_as_a_try_does() {
        let place = Place::empty();
        assert!(place.try_hold_place().is_some_and(|held| held.is_none()));
        place.hold(4);
        let inside = place.lend(|_| place.try_hold_place().is_none());
        assert_eq!(
            inside,
            Some(true),
            "a hold inside the face's own lend is refused"
        );
        {
            let Some(mut held) = place.try_hold_place() else {
                panic!("a free face is held");
            };
            if let Some(value) = held.as_mut() {
                *value += 1;
            }
            assert_eq!(place.try_lend(|transport| *transport), Lend::Held);
        }
        assert_eq!(place.try_lend(|transport| *transport), Lend::Lent(5));
    }

    /// A face's place under the threads that reach it at once, every schedule of them run by the
    /// model checker.
    #[cfg(all(feature = "model", any(unix, windows)))]
    mod searches {
        extern crate std;

        use super::*;
        use wz_host_sync::model::{check, scope};
        use wz_host_sync::Parker;

        /// The send place's column across two threads: a read lends a face's place and waits
        /// inside for the session's lock, which a call holds; the call tries the place and finds
        /// it held, and its wait on the place fails at once rather than closing the cycle, after
        /// which the read takes the lock and its lend ends. Turned red by a wait on a place that
        /// is not checked against the session's rank, which leaves the two threads waiting on each
        /// other, or by a try under that rank that fails.
        #[cfg(all(feature = "std", debug_assertions))]
        #[test]
        fn a_call_holding_the_session_fails_its_wait_on_a_place_a_read_lends() {
            use super::super::{HoldRank, RankHeld};
            use std::panic::{catch_unwind, AssertUnwindSafe};
            check(|| {
                let place = FacePlace::<super::super::Shared, u32>::empty();
                place.hold(3);
                let session = wz_host_sync::Mutex::new(0_u32);
                let (session_held, place_lent) = (Parker::new(), Parker::new());
                scope(|threads| {
                    let read = threads.spawn(|| {
                        session_held.park();
                        place.lend(|value| {
                            place_lent.unpark();
                            let _rank = RankHeld::waited(HoldRank::Session, &session);
                            *session.lock() = *value;
                            *value
                        })
                    });
                    let rank = RankHeld::waited(HoldRank::Session, &session);
                    let state = session.lock();
                    session_held.unpark();
                    place_lent.park();
                    assert_eq!(
                        place.try_lend(|value| *value),
                        Lend::Held,
                        "the read holds the place"
                    );
                    let waited = catch_unwind(AssertUnwindSafe(|| place.lend(|value| *value)));
                    assert!(
                        waited.is_err(),
                        "a wait on the place under the session fails before it waits"
                    );
                    drop(state);
                    drop(rank);
                    assert_eq!(read.join(), Some(3));
                });
                assert_eq!(*session.lock(), 3, "the read took the session in its lend");
                assert_eq!(
                    place.lend(|value| *value),
                    Some(3),
                    "a wait with nothing held"
                );
            });
        }

        /// A send that does not wait finds a face another thread holds and runs nothing, and a
        /// hold that does not wait takes nothing; each finds it again once that thread lets go,
        /// and the hold keeps it then against that thread's try. Turned red by a try or a hold
        /// that waits (`FacePlace::try_hold_place`), or one that takes a held face.
        #[test]
        fn a_face_another_thread_holds_is_neither_lent_nor_held_by_a_try() {
            check(|| {
                let place = FacePlace::<super::super::Shared, u32>::empty();
                place.hold(3);
                let (held, go) = (Parker::new(), Parker::new());
                scope(|threads| {
                    threads.spawn(|| {
                        place.lend(|_| {
                            held.unpark();
                            go.park();
                        });
                    });
                    held.park();
                    assert_eq!(place.try_lend(|transport| *transport), Lend::Held);
                    assert!(place.try_hold_place().is_none());
                    go.unpark();
                });
                {
                    let Some(_held) = place.try_hold_place() else {
                        panic!("the face is free once the other thread let go");
                    };
                    let tried = scope(|threads| {
                        threads
                            .spawn(|| place.try_lend(|transport| *transport))
                            .join()
                    });
                    assert_eq!(tried, Lend::Held);
                }
                assert_eq!(place.try_lend(|transport| *transport), Lend::Lent(3));
            });
        }
    }
}
