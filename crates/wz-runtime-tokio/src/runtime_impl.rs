// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R252 — Concrete [`wz_runtime_core`] impls for the AP profile.
//!
//! Provides [`TokioRuntime`] (spawn + JoinHandle) and [`TokioTime`]
//! (monotonic clock + async sleep) backed by `tokio::task::spawn` and
//! `tokio::time::sleep` respectively. These are the AP-profile half
//! of the §5.P (runtime-services-tier) dual-target contract; the MCU
//! half (CoopRuntime + CoopTime) lands when the lwIP integration round
//! lifts the R63 carry on `wz-runtime-coop`.
//!
//! ## Module shape
//!
//! - [`TokioRuntime`] — unit struct (`#[derive(Copy)]`). All state
//!   lives in the ambient tokio runtime that `tokio::task::spawn`
//!   reads from; the struct itself carries no data so it costs zero
//!   bytes and the trait impl is free-standing.
//! - [`TokioJoinHandle`] — newtype around `tokio::task::JoinHandle<T>`
//!   that implements `Future<Output = Result<T, RuntimeError>>`. The
//!   inner handle is `Unpin`, so the `Future` impl projects without
//!   `pin-project` (no unsafe).
//! - [`TokioTime`] — captures a `tokio::time::Instant` at construction
//!   to serve as the impl-defined monotonic epoch. `now_monotonic_ms`
//!   returns the elapsed milliseconds since that anchor; `sleep`
//!   delegates to `tokio::time::sleep(Duration::from_millis(ms))`.
//!
//! ## What stays in wz-runtime-tokio (not promoted to a trait yet)
//!
//! - **Mutex / RwLock**: R311ar lands the trait shape — Runtime now
//!   exposes `type Mutex<T>` + `type RwLock<T>` GAT associated types
//!   per the R311w decision (option (a) per-runtime type alias). The
//!   tokio impl binds both through the [`crate::sync`] module
//!   (R311y `pub type Mutex<T> = std::sync::Mutex<T>;` /
//!   `pub type RwLock<T> = std::sync::RwLock<T>;`). Existing
//!   direct `std::sync::Mutex<T>` references inside wz-runtime-tokio
//!   stay in place this round; the R311as+ leaf-first migration
//!   replaces them with `wz_runtime_tokio::sync::Mutex` and then
//!   `R::Mutex<...>` once `Session<R, T>` reparam reaches each call
//!   site.
//! - **Allocator concrete impl**: the AP profile keeps using `Box` /
//!   `Vec` directly via the std global allocator. The trait-based
//!   surface lands when MCU buffer-pool work needs it.
//! - **Caller migration**: R252 ships *only* the impls. The R253+
//!   rounds migrate the 111 std/tokio call sites (R230 §5.P
//!   inventory baseline) to trait-mediated dispatch, leaf-first,
//!   `Session` last.

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use core::time::Duration;

use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use wz_runtime_core::{Runtime, RuntimeError, TimeSource, TimeoutElapsed};
#[cfg(wz_wrap_actions)]
use wz_session_core::link::WrapsActions;
use wz_session_core::link::{
    BoxedLinkDriver, HeapRefused, LocalHeld, OwnLocked, SessionRuntime, ShareValues,
};
use wz_session_core::owned_row::OwnedRow;
use wz_session_core::row_link::RowHold;
// The session core declares the unicast items of `SessionRuntime` (and `SessionLinkActions`)
// on features of its own that any crate of the graph may turn on, `transport-unicast` or not;
// the build script relays what it declares as the cfgs `wz_unicast_runtime_items` and
// `wz_wrap_actions` (`build.rs`), which the binding below and what it names read.
#[cfg(wz_unicast_runtime_items)]
use wz_session_core::session_actions::SessionLinkActions;

/// AP-profile [`Runtime`] impl: every spawn routes through
/// `tokio::task::spawn`, every join goes through tokio's
/// [`tokio::task::JoinHandle`]. Zero-sized; cheap to clone and pass
/// around as a generic `R: Runtime` parameter.
///
/// The unit-struct shape mirrors how `tokio::task::spawn` itself is a
/// free function with no receiver — the AP profile does not bind
/// runtime instances explicitly; whichever `tokio::runtime::Runtime`
/// is current at `.spawn(..)` time is the one the task lands on.
/// Construct via `TokioRuntime` directly; the auto-derived `Default`
/// impl exists so generic `T: Default` call sites compose, but
/// `TokioRuntime::default()` literally is the same value as
/// `TokioRuntime` (clippy::default_constructed_unit_structs flags
/// the explicit `::default()` call as redundant on unit structs).
///
/// MCU side will likely diverge here: embassy's executor needs an
/// explicit handle (`Spawner`), so a future `EmbassyRuntime` will
/// carry that handle by value or reference. The trait stays uniform.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioRuntime;

impl Runtime for TokioRuntime {
    type JoinHandle<T>
        = TokioJoinHandle<T>
    where
        T: Send + 'static;

    // R311ar — Runtime trait Mutex/RwLock GAT lands; tokio profile
    // binds through the per-runtime alias module `crate::sync` (R311y
    // R311w option (a) mechanical realisation). Direct
    // `std::sync::Mutex<T>` references inside wz-runtime-tokio
    // continue to live behind the `crate::sync` re-export so the
    // R311as+ leaf-first migration to `R::Mutex<...>` at call sites
    // does not need a parallel binding here.
    type Mutex<T>
        = crate::sync::PlainMutex<T>
    where
        T: Send + 'static;
    type RwLock<T>
        = crate::sync::RwLock<T>
    where
        T: Send + Sync + 'static;

    fn spawn<F>(&self, fut: F) -> Self::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        TokioJoinHandle {
            inner: tokio::spawn(crate::runtime_pool::in_caller_span(fut)),
        }
    }

    // R311ct — closure-scoped mutex access. The AP profile recovers from a
    // panicking holder (a panicking observer task must not stop the shutdown
    // paths -- Subscriber Drop / Queryable Drop / LivelinessToken Drop /
    // LivelinessSubscriber Drop -- from unregistering their ids, or the ids
    // leak). The lock is [`crate::sync::PlainMutex`], which is never poisoned
    // and so has nothing to recover from: the value is as the panic left it,
    // which is what `poisoned.into_inner()` handed back.
    fn with_mutex_mut<T, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U
    where
        T: Send + 'static,
    {
        mutex.with(f)
    }

    // A mutex held by another answers `None` to a take that does not wait.
    fn take_mutex_mut<T, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U>
    where
        T: Send + 'static,
    {
        let held = if wait {
            Some(mutex.guard())
        } else {
            mutex.try_lock_guard()
        };
        held.map(|mut held| f(&mut held))
    }

    // R311di-pre-e — construction-side Mutex/RwLock helpers. The mutex is
    // the session's [`crate::sync::PlainMutex`]; the RwLock stays the std
    // one, which nothing on the per-message path takes.
    // The caller's place is the lock's class for the lock-order checker of a debug build: every
    // mutex of the session's generic code is made here, and one class for all of them would read
    // the orders of two different locks as the orders of one.
    #[cfg_attr(debug_assertions, track_caller)]
    fn new_mutex<T>(value: T) -> Self::Mutex<T>
    where
        T: Send + 'static,
    {
        crate::sync::PlainMutex::new(value)
    }

    fn new_rwlock<T>(value: T) -> Self::RwLock<T>
    where
        T: Send + Sync + 'static,
    {
        crate::sync::RwLock::new(value)
    }

    // A sender's conduit: held while its sender waits for room, which the lock-order checker
    // of a debug build allows under it and holds its waiting takers to (`crate::sync`).
    #[cfg_attr(debug_assertions, track_caller)]
    fn new_mutex_held_across_waits<T>(value: T) -> Self::Mutex<T>
    where
        T: Send + 'static,
    {
        crate::sync::PlainMutex::held_across_waits(value)
    }
}

/// The AP profile's implementation of the §2.5 plugin-tier entropy
/// port ([`wz_session_core::entropy::EntropySource`]): OS-backed
/// cryptographic entropy via `getrandom`.
///
/// A unit struct because the source is a syscall, not a peripheral — there is
/// no handle a board would own. It exists so the port has an implementor on
/// BOTH profiles rather than only the one that needed it: the MCU construction
/// seam takes an `EntropySource`, and a port with a single implementor is a
/// shape nobody has checked composes. It is also what lets an MCU board's own
/// source be diffed against the AP one, since the trait fixes the byte order
/// of `try_next_u64`.
///
/// The AP's own `new_session_actions` draws through this, so the two profiles'
/// construction seams differ in their SOURCE and in nothing else — which is
/// the asymmetry that produced the MCU constant in the first place.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsEntropy;

impl wz_session_core::entropy::EntropySource for OsEntropy {
    /// Delegates to `getrandom`, which fills completely or fails — the
    /// no-partial-fill half of the port's contract, satisfied by the source
    /// rather than re-checked here.
    fn try_fill_bytes(
        &mut self,
        buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        getrandom::getrandom(buf).map_err(|_| wz_session_core::entropy::EntropyUnavailable)
    }
}

/// AP-profile [`SessionRuntime`] binding: the link sink is an
/// `Arc<dyn BoxedLinkDriver + Send + Sync>` so the driver trait object
/// can be shared across the multi-thread tokio runtime's worker threads
/// (each native session action closure captures a clone of the `Arc`).
/// The `+ Send + Sync` lives on the *stored type* here rather than on
/// the `BoxedLinkDriver` trait itself, so the lwIP MCU profile is free
/// to bind a `!Send` `Rc<dyn BoxedLinkDriver>` without an `unsafe impl
/// Send` hack (see [`wz_session_core::link::BoxedLinkDriver`] doc).
impl ShareValues for TokioRuntime {
    // The host's allocator ends the program on a refusal before `Arc::new` returns, so this
    // profile answers every share with its pointer.
    fn share<U>(value: U) -> Result<Self::Shared<U>, HeapRefused> {
        Ok(Arc::new(value))
    }
}

impl SessionRuntime for TokioRuntime {
    type LinkSink = Arc<dyn BoxedLinkDriver + Send + Sync>;

    // The AP profile picks its link at run time: the driver is the trait object, as the sink
    // erases it (without the `+ Send + Sync` the sink stores it under).
    type Driver = dyn BoxedLinkDriver;

    // R311y205 (transport-multilink IMPL-2b-i) — the AP shareable pointer is
    // `Arc`: the multilink aggregation core is shared across the per-link drive
    // loops the multi-thread runtime may move between worker threads, so the
    // refcount must be atomic (`Send + Sync` when the value is). The MCU profile
    // binds `Rc` instead (single-task, no atomics → M0+).
    type Shared<U> = Arc<U>;

    // A link's handles outlive the rest of its session, so it owns what it reads of it.
    type Settings = wz_session_core::session_settings::OwnSettings;

    // R2708 (open-debt item 785) — the AP profile's per-iteration work is the
    // session's buffered-subscription drains. The loop awaits them every
    // iteration, which is what makes a slow consumer stop this session reading
    // its link instead of stopping only the host that remembered to wire a
    // stage. `wz-session-core` never names this type; it only default-constructs
    // it, which is why the drain being `async` stays this crate's business.
    #[cfg(feature = "transport-unicast")]
    type IterationWork = crate::session::BufferedRegistry;
    // Without the unicast session there is no subscription to buffer, so the
    // work is empty BY CONSTRUCTION rather than by a runtime check.
    #[cfg(not(feature = "transport-unicast"))]
    type IterationWork = ();

    // The session is shared by worker threads, so what its holders write without a lock is
    // atomic, and what they reach one at a time is behind the profile's lock.
    type Flag = core::sync::atomic::AtomicBool;
    type Word = core::sync::atomic::AtomicU64;
    // No row of the peer is kept: the kernel keeps the gates, one for every link of a session.
    type KernelPeer = wz_session_core::peer_row::PeerCommon<core::sync::atomic::AtomicU64>;
    type Count = core::sync::atomic::AtomicU32;
    type Local<T>
        = crate::sync::PlainMutex<T>
    where
        T: Send + 'static;

    #[cfg_attr(debug_assertions, track_caller)]
    fn new_local<T>(value: T) -> Self::Local<T>
    where
        T: Send + 'static,
    {
        crate::sync::PlainMutex::new(value)
    }

    // A lock, which never refuses: an access from inside another of the same value is the lock's
    // to answer, as any second hold of it is.
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Result<U, LocalHeld>
    where
        T: Send + 'static,
    {
        Ok(local.with(f))
    }

    // A value of its own lock is the profile's lock, held across a sender's wait for room.
    type OwnLock<T>
        = Self::Mutex<T>
    where
        T: OwnLocked;

    // Its class to the lock-order check is where the session core keeps the value, so the partition
    // counted under a conduit is not taken for the cache a conduit is waited for under.
    #[cfg_attr(debug_assertions, track_caller)]
    fn own_lock<T: OwnLocked>(value: T) -> Self::OwnLock<T> {
        Self::new_mutex_held_across_waits(value)
    }

    fn with_own_lock<T: OwnLocked, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U {
        Self::with_mutex_mut(lock, f)
    }

    // R311ja — the AP action handle is `Arc`: the multi-thread runtime
    // clones it into spawned query / reply tasks that may move across
    // worker threads, so the refcount must be atomic (`Send + Sync`). The
    // lwIP MCU profile binds `Rc` instead (single-task, no atomics → M0+).
    // Bound where the session core declares it, which its metadata says
    // (`wz_unicast_runtime_items`), not where this crate's `transport-unicast` is.
    #[cfg(wz_unicast_runtime_items)]
    type ActionsHandle<T: TimeSource> = Arc<SessionLinkActions<Self, T>>;

    // The AP's one source is the OS's, which no session owns: a zero-sized value stands for it
    // in every binding.
    #[cfg(wz_unicast_runtime_items)]
    type EntropyDraw = OsEntropy;

    // The transmit half owns its link's row by value: the senders of the worker threads share no
    // lock of the session's, so each resolves the generation the row's placer moved under the
    // row's counted hold, and a reconnect replaces the link by a retire, a reclaim once no send
    // holds it and a placement (`OwnedRow::try_replace`).
    type LinkPlace = LinkRow;

    type LinkHold<'a> = LinkRowHold<'a>;

    fn place_link(sink: Self::LinkSink) -> Self::LinkPlace {
        OwnedRow::of(sink)
    }

    fn hold_link(place: &Self::LinkPlace) -> Option<Self::LinkHold<'_>> {
        place.hold().map(LinkRowHold)
    }
}

#[cfg(wz_wrap_actions)]
impl WrapsActions for TokioRuntime {
    fn wrap_actions<T: TimeSource>(
        actions: SessionLinkActions<Self, T>,
    ) -> Result<Self::ActionsHandle<T>, HeapRefused> {
        let actions = Arc::new(actions);
        // R2952 (open-debt item 835) — the block-first hand-off, installed on
        // every binding: a block-first message whose slot the core granted is
        // pushed on a blocking thread, upstream's own seam
        // (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `zenoh_runtime::ZRuntime::Net.spawn_blocking(move || {`),
        // and the sender returns at once. WEAK, so the session does not keep
        // itself alive through its own hand-off; a job for a session already
        // gone has nowhere to go and is dropped.
        let weak = Arc::downgrade(&actions);
        actions.install_block_first_handoff(Box::new(move |job| {
            let weak = weak.clone();
            crate::runtime_pool::WzRuntime::Net.spawn_blocking(move || {
                if let Some(actions) = weak.upgrade() {
                    actions.run_block_first_job(job);
                }
            });
        }));
        Ok(actions)
    }
}

/// The row a tokio session's transmit half owns its link in ([`SessionRuntime::LinkPlace`]).
pub type LinkRow = OwnedRow<Arc<dyn BoxedLinkDriver + Send + Sync>, AtomicU64>;

/// A send's hold of a [`LinkRow`], lending the link's driver until it is dropped.
pub struct LinkRowHold<'a>(RowHold<'a, Arc<dyn BoxedLinkDriver + Send + Sync>, AtomicU64>);

impl core::ops::Deref for LinkRowHold<'_> {
    type Target = dyn BoxedLinkDriver;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &**self.0
    }
}

/// Wrapper around `tokio::task::JoinHandle<T>` that adapts the
/// `Result<T, JoinError>` poll output to the trait-mandated
/// `Result<T, RuntimeError>`. The wrapper is `Send + 'static`
/// (tokio's JoinHandle is) so it satisfies the
/// [`Runtime::JoinHandle`] GAT bounds.
///
/// Dropping a `TokioJoinHandle` does NOT cancel the spawned task —
/// matches tokio's own `JoinHandle` semantics where `abort` is
/// opt-in and `drop` only releases the join channel. For deliberate
/// task cancellation, call [`Self::abort`] explicitly (R257).
///
/// ## R257 — JoinError disambiguation
///
/// The [`Future`] impl maps `tokio::task::JoinError` to one of two
/// [`RuntimeError`] variants based on `JoinError::is_cancelled()`
/// vs `JoinError::is_panic()`:
///
/// - panic → [`RuntimeError::JoinFailed`]
/// - cancellation → [`RuntimeError::JoinCancelled`]
///
/// Prior rounds collapsed both into JoinFailed; the disambiguation
/// lets shutdown paths distinguish "code broke" from "we asked the
/// task to stop". The trait-level contract (`Result<T,
/// RuntimeError>`) is unchanged; only the variant routing
/// sharpened.
///
/// ## R266 — JoinFailed panic payload capture
///
/// When `is_panic()` matches, the impl extracts the panic payload
/// via `JoinError::into_panic()` and stuffs it into
/// `RuntimeError::JoinFailed { payload: Some(box) }` (available
/// under `feature = "alloc"`, which the AP profile transitively
/// enables via `wz-runtime-core`'s `std` feature). Callers
/// downcast the payload through
/// [`RuntimeError::panic_payload`] to recover the original panic
/// message — typically `String` (from `panic!("{}", msg)`) or
/// `&'static str` (from `panic!("literal")`). Display surfaces
/// the message inline when one of those two types matches; an
/// unknown payload type falls back to the plain "panicked"
/// message string.
#[derive(Debug)]
pub struct TokioJoinHandle<T> {
    inner: tokio::task::JoinHandle<T>,
}

impl<T> TokioJoinHandle<T> {
    /// Wrap a tokio handle. The sibling
    /// [`PartitionedRuntime`](crate::runtime_pool::PartitionedRuntime) spawns
    /// through a named runtime's `Handle` rather than through `tokio::spawn`,
    /// and returns the same wz-facing handle type; the wrapper's field stays
    /// private so that is the only way in.
    pub(crate) fn from_tokio(inner: tokio::task::JoinHandle<T>) -> Self {
        Self { inner }
    }

    /// R257 — abort the spawned task. Cooperative cancellation:
    /// the task receives a cancellation signal at its next yield
    /// point (every `.await` is a yield point under tokio). After
    /// abort, polling the handle eventually resolves to
    /// `Err(RuntimeError::JoinCancelled)`. Idempotent — calling
    /// abort on an already-completed task is a no-op.
    ///
    /// Mirrors `tokio::task::JoinHandle::abort` with the trait
    /// crate's error vocabulary. Not exposed on the
    /// [`crate::runtime_impl::TokioRuntime`] trait surface
    /// because the [`Runtime`] trait skeleton (R251) deliberately
    /// scoped abort out — adding it would require either a trait
    /// extension or a separate `Cancellable` trait. The
    /// struct-level abort here is the pragmatic AP-profile escape
    /// hatch zenoh-pico shutdown paths need.
    pub fn abort(&self) {
        self.inner.abort();
    }
}

impl<T> Future for TokioJoinHandle<T>
where
    T: Send + 'static,
{
    type Output = Result<T, RuntimeError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // `tokio::task::JoinHandle<T>` is `Unpin`, so we can take a
        // plain `&mut` from a pinned `Self` and re-pin it for the
        // inner poll. No unsafe, no pin-project crate needed.
        match Pin::new(&mut self.inner).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Ok(value)) => Poll::Ready(Ok(value)),
            Poll::Ready(Err(join_error)) => {
                // R257 — disambiguate JoinError. `is_cancelled()`
                // wins over `is_panic()` when both happen to be
                // true (zenoh-pico semantic: shutdown intent
                // dominates even if the task also panicked mid-
                // cancellation). The two are mutually exclusive in
                // practice; the ordering is a defence-in-depth.
                if join_error.is_cancelled() {
                    Poll::Ready(Err(RuntimeError::JoinCancelled))
                } else {
                    // R266 — extract the panic payload via
                    // JoinError::into_panic(). This consumes the
                    // JoinError (the ownership transfer is
                    // explicit: into_panic moves the boxed Any
                    // out of the JoinError). The matching
                    // !is_cancelled branch above guarantees
                    // is_panic() == true, so into_panic does not
                    // panic on a non-panic JoinError.
                    let payload = join_error.into_panic();
                    Poll::Ready(Err(RuntimeError::join_failed_with_payload(Some(payload))))
                }
            }
        }
    }
}

/// AP-profile [`TimeSource`] impl: monotonic clock anchored at the
/// `TokioTime` construction time, `tokio::time::sleep` for the async
/// sleep contract.
///
/// Construction is cheap (one `Instant::now()` syscall on most
/// platforms; on Linux this is `clock_gettime(CLOCK_MONOTONIC)`).
/// `Copy` so generic callers can pass a `TokioTime` by value freely
/// — the inner [`tokio::time::Instant`] is itself `Copy`.
///
/// ## Monotonic guarantee scope
///
/// The trait contract guarantees monotonicity *within a single
/// TimeSource instance*. Two different `TokioTime` values constructed
/// at different program times will use the same underlying tokio
/// monotonic clock but report different epochs, so values are not
/// comparable across instances. wz callers that need a single
/// shared epoch should construct one `TokioTime` at session bootstrap
/// and pass it as a shared `&TokioTime` (or `T: TimeSource` generic).
///
/// ## `now_monotonic_ms` overflow
///
/// `Duration::as_millis()` returns `u128`. We cast to `u64` via
/// `as u64`; the cast truncates the upper bits but `u64` ms is ~584
/// million years — far beyond any conceivable session lifetime. The
/// truncation is therefore unobservable in practice; the cast is
/// also the canonical pattern for "milliseconds since boot" in
/// embedded systems where the wider `u128` would just bloat code.
///
/// ## A time base the program supplies (`program-time`)
///
/// A clock made over a program's time base (`TokioTime::on_time_base`) reads and waits on the
/// program's time in place of tokio's: a session timed by it is unmoved by the wall clock, and a
/// wait of it ends when the program's time passes it and the program says so. tokio's own timers
/// (`tokio::time::pause` and `advance`) are a test facility of one runtime and not a clock a
/// program can drive, so the waits are the time base's own (`wz_node_time::time_base`). Still
/// `Copy`: the clock holds a reference to the time base, and the session it times holds the time
/// base itself for as long as it runs.
#[derive(Debug, Clone, Copy)]
pub struct TokioTime {
    epoch: tokio::time::Instant,
    /// The program's time base and the reading this clock counts from, which every reading and
    /// every wait of the clock follows when it is set.
    #[cfg(feature = "program-time")]
    program: Option<ProgramEpoch>,
}

/// A program's time base and the reading a [`TokioTime`] made over it counts from.
#[cfg(feature = "program-time")]
#[derive(Debug, Clone, Copy)]
struct ProgramEpoch {
    time: wz_node_time::time_base::TimeBaseRef,
    epoch_ns: u64,
}

#[cfg(feature = "program-time")]
impl ProgramEpoch {
    /// The program's time since this clock was made, in nanoseconds.
    fn elapsed_ns(&self) -> u64 {
        self.time.now_ns().saturating_sub(self.epoch_ns)
    }

    /// A wait of `ms` milliseconds of the program's time, from its reading now.
    fn sleep_ms(&self, ms: u64) -> wz_node_time::time_base::ProgramSleep {
        let deadline_ns = self
            .time
            .now_ns()
            .saturating_add(ms.saturating_mul(1_000_000));
        self.time.sleep_until(deadline_ns)
    }
}

/// The wait a [`TokioTime`] makes: on the program's time base, or tokio's. A future of its own,
/// so the clock's sleep is the wait itself, and not an `async` block that would hold it twice: as
/// the value it captured and as the one it matched out of it to await.
#[cfg(feature = "program-time")]
#[must_use = "futures do nothing unless polled"]
enum Wait {
    Program(wz_node_time::time_base::ProgramSleep),
    Wall(tokio::time::Sleep),
}

#[cfg(feature = "program-time")]
impl Future for Wait {
    type Output = ();

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        // SAFETY: the variant's wait is pinned structurally: it is never moved out of a pinned
        // `Wait`, which has no `Drop` of its own and is never written to once made.
        match unsafe { self.get_unchecked_mut() } {
            // SAFETY: as above, the program's wait stays where it is for as long as `self` is
            // pinned.
            Wait::Program(program) => unsafe { std::pin::Pin::new_unchecked(program) }.poll(cx),
            // SAFETY: as above.
            Wait::Wall(wall) => unsafe { std::pin::Pin::new_unchecked(wall) }.poll(cx),
        }
    }
}

impl TokioTime {
    /// Construct a new `TokioTime`, anchoring its monotonic epoch at
    /// the current `tokio::time::Instant`.
    pub fn new() -> Self {
        Self {
            epoch: tokio::time::Instant::now(),
            #[cfg(feature = "program-time")]
            program: None,
        }
    }

    /// A clock that reads `time`, a time base the program supplies, in place of tokio's: its
    /// readings count from `time`'s reading now, and each of its waits ends when the program's
    /// time passes it and the program says so (`TimeBaseHold::advanced`), however long the wall
    /// clock has run.
    #[cfg(feature = "program-time")]
    pub fn on_time_base(time: wz_node_time::time_base::TimeBaseRef) -> Self {
        Self {
            epoch: tokio::time::Instant::now(),
            program: Some(ProgramEpoch {
                time,
                epoch_ns: time.now_ns(),
            }),
        }
    }
}

impl Default for TokioTime {
    fn default() -> Self {
        Self::new()
    }
}

/// `fut` raced against `ms` milliseconds of `clock`: [`TimeSource::timeout`] for a future that
/// borrows, which that one cannot take, so a bound a session keeps on its own clock reaches a
/// wait that is not `'static`. The future is polled first, as tokio's timeout polls it: one that
/// is ready when the time passes has finished in time, and one that is never idle is ended all the
/// same.
///
/// A named future ([`TimeoutOn`]) and not an `async fn`: an `async fn` keeps its argument and
/// the future it moves into its race as two values of its state, so each bound an open passed
/// through held the open twice, and the bounds nest.
pub fn timeout_on<'c, C, F>(
    clock: &'c C,
    ms: u64,
    fut: F,
) -> TimeoutOn<F, impl Future<Output = ()> + 'c>
where
    C: TimeSource,
    F: Future,
{
    TimeoutOn::new(fut, clock.sleep(ms))
}

/// `fut` raced against `deadline`, `fut` polled first: the future [`timeout_on`] answers with.
/// It holds each of the two once, where it is pinned.
#[must_use = "futures do nothing unless polled"]
pub struct TimeoutOn<F, S> {
    fut: F,
    deadline: S,
}

impl<F, S> TimeoutOn<F, S> {
    /// `fut` raced against `deadline`.
    pub fn new(fut: F, deadline: S) -> Self {
        Self { fut, deadline }
    }
}

impl<F, S> Future for TimeoutOn<F, S>
where
    F: Future,
    S: Future<Output = ()>,
{
    type Output = Result<F::Output, TimeoutElapsed>;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        // SAFETY: the two fields are pinned structurally: neither is moved out of a pinned
        // `TimeoutOn`, which has no `Drop` of its own and is `Unpin` only where both are.
        let this = unsafe { self.get_unchecked_mut() };
        // SAFETY: as above, `fut` stays where it is for as long as `self` is pinned.
        let fut = unsafe { std::pin::Pin::new_unchecked(&mut this.fut) };
        if let std::task::Poll::Ready(out) = fut.poll(cx) {
            return std::task::Poll::Ready(Ok(out));
        }
        // SAFETY: as above, for `deadline`.
        let deadline = unsafe { std::pin::Pin::new_unchecked(&mut this.deadline) };
        // Outside the task's cooperative budget, which a tokio sleep asks for before it reads the
        // time: a future that spent the whole budget in its every poll would leave the bound
        // unread for good. Reading it is one step a poll, so it starves nothing.
        std::pin::pin!(tokio::task::coop::unconstrained(deadline))
            .poll(cx)
            .map(|()| Err(TimeoutElapsed))
    }
}

/// `duration` in the whole milliseconds a [`TimeSource`] waits in, rounded up, so a wait never
/// ends before the duration it stands for; past `u64::MAX` milliseconds it is `u64::MAX`, which a
/// wait reads as never.
pub fn whole_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros().div_ceil(1000)).unwrap_or(u64::MAX)
}

impl TimeSource for TokioTime {
    fn now_monotonic_ms(&self) -> u64 {
        #[cfg(feature = "program-time")]
        if let Some(program) = self.program {
            return program.elapsed_ns() / 1_000_000;
        }
        // Saturating cast u128 → u64; see struct doc-comment on
        // why truncation is unobservable in practice.
        self.epoch.elapsed().as_millis() as u64
    }

    fn now_monotonic_us(&self) -> u64 {
        #[cfg(feature = "program-time")]
        if let Some(program) = self.program {
            return program.elapsed_ns() / 1_000;
        }
        // The same truncation as the millisecond reading, and the same epoch.
        self.epoch.elapsed().as_micros() as u64
    }

    #[cfg(feature = "program-time")]
    fn sleep(&self, ms: u64) -> impl Future<Output = ()> + Send + '_ {
        // The wait is made here, as tokio's sleep fixes its deadline when it is made, and the
        // future only awaits it.
        match self.program {
            Some(program) => Wait::Program(program.sleep_ms(ms)),
            None => Wait::Wall(tokio::time::sleep(Duration::from_millis(ms))),
        }
    }

    #[cfg(not(feature = "program-time"))]
    fn sleep(&self, ms: u64) -> impl Future<Output = ()> + Send + '_ {
        // `tokio::time::sleep` returns a `'static` Sleep future
        // (no borrow from `self`), so the RPITIT bound `+ '_`
        // (the &self lifetime) is satisfied trivially. The fact
        // that we even thread `&self` is contract-shape only —
        // the impl ignores `self` because the tokio API is
        // free-standing.
        tokio::time::sleep(Duration::from_millis(ms))
    }

    /// The race of [`timeout_on`], on this clock's own sleep: a named future and not an `async fn`,
    /// which would keep `fut` twice, as its argument and as the value it races.
    fn timeout<F>(
        &self,
        ms: u64,
        fut: F,
    ) -> impl Future<Output = Result<F::Output, TimeoutElapsed>> + Send + '_
    where
        F: Future + Send + 'static,
        F::Output: Send,
    {
        TimeoutOn::new(fut, self.sleep(ms))
    }
}

#[cfg(test)]
mod compile_time_assertions {
    use super::*;

    // R258 — public Phase W contract trait-bound fixity. Same
    // pattern as wz_runtime_core::error::compile_time_assertions:
    // never-called closures whose body is the bound-check; a
    // regression on Send / Sync / Copy / Default fails the build.
    fn _assert_send<T: Send>() {}
    fn _assert_sync<T: Sync>() {}
    fn _assert_send_sync<T: Send + Sync>() {}

    const _: fn() = || {
        _assert_send_sync::<TokioRuntime>();
        _assert_send_sync::<TokioTime>();
        // TokioJoinHandle is Send (matches tokio's JoinHandle)
        // but NOT Sync — single-consumer join semantic; mirror
        // tokio::task::JoinHandle which is Send + !Sync.
        _assert_send::<TokioJoinHandle<()>>();
        _assert_send::<TokioJoinHandle<String>>();
    };

    // R311ar — Runtime trait Mutex/RwLock GAT bound fixity. Pins the
    // contract that `<TokioRuntime as Runtime>::Mutex<T>` and
    // `<TokioRuntime as Runtime>::RwLock<T>` satisfy `Send + Sync +
    // 'static` for representative T (u32 trivially-Send, String
    // alloc-Send). A regression that re-binds the alias to a
    // non-Sync wrapper (e.g. tokio::sync::Mutex without an
    // appropriate guard layer) fails this assertion at compile time.
    const _: fn() = || {
        _assert_send_sync::<<TokioRuntime as Runtime>::Mutex<u32>>();
        _assert_send_sync::<<TokioRuntime as Runtime>::Mutex<String>>();
        _assert_send_sync::<<TokioRuntime as Runtime>::RwLock<u32>>();
        _assert_send_sync::<<TokioRuntime as Runtime>::RwLock<String>>();
    };

    // Stage 2b — SessionRuntime::LinkSink fixity. Pins that the AP
    // profile's link sink stays `Send + Sync` (so a shared
    // `Arc<SessionLinkActions<TokioRuntime>>` remains cross-thread on
    // the multi-thread tokio runtime) and `Clone` (the shared-by-
    // refcount contract). A regression that re-binds LinkSink to a
    // non-Send wrapper, or that re-adds `Send + Sync` onto the pure
    // `BoxedLinkDriver` trait and breaks the MCU `!Send` Rc binding,
    // surfaces here at compile time.
    const _: fn() = || {
        fn _assert_clone<T: Clone>() {}
        _assert_send_sync::<<TokioRuntime as SessionRuntime>::LinkSink>();
        _assert_clone::<<TokioRuntime as SessionRuntime>::LinkSink>();
    };

    // R258 — generic composition smoke test. Validates that the
    // R: Runtime + T: TimeSource trait pair is actually usable
    // from production-shaped generic code (the trajectory toward
    // Session<R, T> reparameterisation per the §5.P leaf-first
    // guidance). This function never executes; its body just
    // exercises every public trait method against generic R + T.
    fn runtime_and_time_compose_in_generic_code<R, T>(rt: &R, clock: &T)
    where
        R: Runtime,
        T: TimeSource + Clone + Send + 'static,
    {
        let clock_for_task = clock.clone();
        let _handle: R::JoinHandle<u64> = rt.spawn(async move {
            clock_for_task.sleep(1).await;
            clock_for_task.now_monotonic_ms()
        });
        let _ts: u64 = clock.now_monotonic_ms();
        // R311ac — exercise TimeSource::timeout in generic code so
        // a future Session<R, T> reparam round can compose
        // `clock.timeout(ms, fut)` over a generic clock without
        // surfacing a missing-method or wrong-bound error at the
        // first concrete-impl swap.
        let clock_for_timeout = clock.clone();
        let _timeout_handle: R::JoinHandle<Result<u64, TimeoutElapsed>> = rt.spawn(async move {
            let inner: async_inner::AsyncInner =
                async_inner::AsyncInner::with_clock_ms(clock_for_timeout.now_monotonic_ms());
            clock_for_timeout
                .timeout(100, inner.eventually_ready())
                .await
        });
        // R311ar — exercise R::Mutex<T> / R::RwLock<T> GAT in generic
        // code so the future Session<R, T> reparam round can compose
        // `Arc<R::Mutex<...>>` (Session::observer migration target)
        // and `Arc<R::RwLock<...>>` without surfacing a missing-type
        // or wrong-bound error at the first concrete-impl swap. The
        // trait-level `Send + Sync + 'static where T: Send + 'static`
        // bound is what makes the cross-thread `Arc<R::Mutex<...>>`
        // pattern viable; the assert_send_sync calls below pin the
        // contract from the generic side mirror of the concrete
        // Mutex / RwLock assertions above.
        fn _generic_mutex_bound_holds<R, T>()
        where
            R: Runtime,
            T: Send + 'static,
        {
            fn assert_send_sync_static<X: Send + Sync + 'static>() {}
            assert_send_sync_static::<R::Mutex<T>>();
        }
        // RwLock requires T: Send + Sync (shared-read semantic; see
        // Runtime::RwLock doc-comment). Split helper preserves the
        // generic bound difference so a future relaxation regression
        // on either side surfaces precisely.
        fn _generic_rwlock_bound_holds<R, T>()
        where
            R: Runtime,
            T: Send + Sync + 'static,
        {
            fn assert_send_sync_static<X: Send + Sync + 'static>() {}
            assert_send_sync_static::<R::RwLock<T>>();
        }
        _generic_mutex_bound_holds::<R, u32>();
        _generic_mutex_bound_holds::<R, String>();
        _generic_rwlock_bound_holds::<R, u32>();
        _generic_rwlock_bound_holds::<R, String>();
    }

    // The generic above at the profile's own runtime and clock, so its bounds are checked
    // against them and it has a reader.
    const _: fn(&TokioRuntime, &TokioTime) = runtime_and_time_compose_in_generic_code;

    // Inline helper module so the generic-composition smoke fn above
    // has a real owned `Future + Send + 'static` to thread through
    // `T::timeout` — `async { … }` blocks borrow `clock` and break
    // the `'static` bound. The helper resolves to `u64` (the same
    // shape `now_monotonic_ms` returns) so the `R::JoinHandle<…>`
    // type ascription on the timeout spawn carries `Result<u64,
    // TimeoutElapsed>` as the outer Future's Output.
    mod async_inner {
        pub(super) struct AsyncInner {
            pub(super) anchor_ms: u64,
        }

        impl AsyncInner {
            pub(super) fn with_clock_ms(anchor_ms: u64) -> Self {
                Self { anchor_ms }
            }

            pub(super) async fn eventually_ready(self) -> u64 {
                // Returns immediately — the generic-composition test
                // only exercises trait method shapes, not real
                // timing. Body is a single arithmetic op so the
                // compiler cannot fold the async block away.
                self.anchor_ms.wrapping_add(1)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use portable_atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::time::{timeout, Duration as TokioDuration};

    /// A bound ends a future that never goes idle and spends its task's whole cooperative budget
    /// in every poll, as a loop of socket calls that answer at once does. Turned red by a bound
    /// whose sleep is read within that budget, which is spent each time its turn comes.
    #[tokio::test(start_paused = true)]
    async fn a_bound_ends_a_future_that_spends_the_whole_budget_in_every_poll() {
        let clock = TokioTime::new();
        let busy = async {
            for _ in 0..1 << 20 {
                tokio::task::coop::consume_budget().await;
            }
            "the bound never ended the future"
        };
        let bounded = timeout_on(&clock, 10, busy);
        tokio::time::advance(TokioDuration::from_millis(20)).await;
        assert_eq!(bounded.await, Err(TimeoutElapsed));
    }

    /// Both runtimes' take runs on a free value whether it waits or not, and one that does not
    /// wait answers `None` with nothing run while the value is held. Turned red by a take that
    /// reads its `wait` the other way round, which waits on its own thread's hold.
    #[test]
    fn a_take_that_does_not_wait_is_refused_a_held_value() {
        fn takes<R: Runtime>() {
            let value = R::new_mutex(1u32);
            let mut ran = false;
            let tried = R::with_mutex_mut(&value, |held| {
                *held += 1;
                R::take_mutex_mut(&value, false, |_| ran = true)
            });
            assert_eq!((tried, ran), (None, false));
            for wait in [true, false] {
                assert_eq!(R::take_mutex_mut(&value, wait, |held| *held), Some(2));
            }
        }
        takes::<TokioRuntime>();
        takes::<crate::runtime_pool::PartitionedRuntime>();
    }

    #[tokio::test]
    async fn tokio_runtime_spawn_resolves_to_future_output() {
        let rt = TokioRuntime;
        let handle = rt.spawn(async { 42_u32 });
        let result = handle.await;
        // R266 — RuntimeError no longer impls PartialEq under
        // `feature = "alloc"`, so `Result<T, RuntimeError>` is
        // not PartialEq either. Switch to unwrap + value compare;
        // the unwrap panics surface the actual error variant in
        // the test output for diagnosis.
        assert_eq!(result.expect("spawn succeeded"), 42);
    }

    #[tokio::test]
    async fn tokio_runtime_spawn_unit_output_resolves_to_ok_unit() {
        let rt = TokioRuntime;
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_cb = fired.clone();
        let handle = rt.spawn(async move {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        });
        let result = handle.await;
        // R266 — see panic_resolves_to_join_failed comment.
        result.expect("spawn returned RuntimeError");
        assert_eq!(fired.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn tokio_runtime_spawn_panic_resolves_to_join_failed() {
        // R257 — JoinFailed now means panic specifically (not the
        // earlier collapsed panic+cancel union). Cancellation
        // resolves to JoinCancelled per the sibling abort test.
        let rt = TokioRuntime;
        let handle = rt.spawn(async {
            panic!("intentional panic for JoinFailed test");
        });
        let result: Result<(), RuntimeError> = handle.await;
        // R266 — RuntimeError no longer implements PartialEq under
        // `feature = "alloc"` (the JoinFailed payload `Box<dyn Any
        // + Send>` is not comparable); switch the assertion to
        // matches! which keys on the variant shape. The payload
        // is verified separately by the panic_payload downcast
        // test below.
        assert!(
            matches!(result, Err(RuntimeError::JoinFailed { .. })),
            "expected JoinFailed, got {result:?}"
        );
    }

    #[tokio::test]
    async fn tokio_runtime_panic_payload_round_trips_through_join_handle() {
        // R266 — the panic payload extracted from
        // JoinError::into_panic must round-trip through
        // RuntimeError::panic_payload and downcast to the
        // original `&'static str`. Pins the wire contract that
        // `panic!("literal")` panics surface their message bytes
        // via the payload accessor.
        let rt = TokioRuntime;
        let handle = rt.spawn(async {
            panic!("payload-round-trip-marker");
        });
        let result: Result<(), RuntimeError> = handle.await;
        let err = result.expect_err("task should have panicked");
        let payload = err
            .panic_payload()
            .expect("JoinFailed carries the captured panic payload");
        let msg = payload
            .downcast_ref::<&'static str>()
            .expect("panic from a string literal downcasts to &'static str");
        assert_eq!(*msg, "payload-round-trip-marker");
        // Also pin Display surface: the message must appear in
        // the formatted error so log-grep callers can pull it
        // out without a separate downcast call.
        assert!(
            err.to_string().contains("payload-round-trip-marker"),
            "Display should embed the payload string, got {err}"
        );
    }

    #[tokio::test]
    async fn tokio_runtime_panic_string_payload_round_trips() {
        // R266 — companion to the `&'static str` test: panics
        // produced via `panic!("{}", formatted)` surface a
        // `String` payload (allocated by the panic formatter).
        // The same panic_payload accessor downcasts to String
        // and Display extracts the suffix.
        let rt = TokioRuntime;
        let handle = rt.spawn(async {
            let dynamic = "formatted-payload-marker".to_string();
            panic!("{}", dynamic);
        });
        let result: Result<(), RuntimeError> = handle.await;
        let err = result.expect_err("task should have panicked");
        let payload = err
            .panic_payload()
            .expect("JoinFailed carries the captured panic payload");
        let msg = payload
            .downcast_ref::<String>()
            .expect("panic from a formatted message downcasts to String");
        assert_eq!(msg, "formatted-payload-marker");
        assert!(err.to_string().contains("formatted-payload-marker"));
    }

    #[tokio::test]
    async fn tokio_runtime_abort_after_completion_is_noop() {
        // R259 — abort against an already-completed task is a
        // no-op (tokio contract: "If the task has already
        // completed, calling abort will not have any effect.").
        // Pin the contract from the wz wrapper's perspective: a
        // post-completion abort does NOT flip Ok(value) into
        // Err(JoinCancelled).
        let rt = TokioRuntime;
        let handle = rt.spawn(async { 42_u32 });
        // Generous wait to let the trivial task complete.
        tokio::time::sleep(TokioDuration::from_millis(50)).await;
        handle.abort();
        // R266 — Result<T, RuntimeError> not PartialEq under
        // alloc; unwrap + value compare.
        assert_eq!(handle.await.expect("post-completion abort no-op"), 42);
    }

    #[tokio::test]
    async fn tokio_runtime_abort_is_idempotent_across_repeated_calls() {
        // R259 — repeated abort calls collapse to a single
        // cancellation outcome. The first abort signals the
        // task; subsequent abort calls are silent no-ops at the
        // tokio layer. Pin from the wz wrapper: triple-abort
        // still resolves to a single JoinCancelled, never
        // panicking or surfacing a different variant.
        let rt = TokioRuntime;
        let handle = rt.spawn(async {
            tokio::time::sleep(TokioDuration::from_secs(60)).await;
        });
        handle.abort();
        handle.abort();
        handle.abort();
        let result: Result<(), RuntimeError> = handle.await;
        assert!(
            matches!(result, Err(RuntimeError::JoinCancelled)),
            "expected JoinCancelled, got {result:?}"
        );
    }

    #[tokio::test]
    async fn tokio_runtime_aborted_handle_resolves_to_join_cancelled() {
        // R257 — abort() routes to RuntimeError::JoinCancelled
        // (distinct from JoinFailed which is panic-only). Spawn a
        // task that would never complete on its own; abort it
        // immediately; the join returns the cancellation variant.
        // The task body's `tokio::time::sleep` reaches a yield
        // point where the cancellation signal lands.
        let rt = TokioRuntime;
        let handle = rt.spawn(async {
            tokio::time::sleep(TokioDuration::from_secs(60)).await;
        });
        handle.abort();
        let result: Result<(), RuntimeError> = handle.await;
        assert!(
            matches!(result, Err(RuntimeError::JoinCancelled)),
            "expected JoinCancelled, got {result:?}"
        );
    }

    #[tokio::test]
    async fn tokio_runtime_join_error_routes_panic_vs_cancel_distinctly() {
        // R257 — JoinFailed vs JoinCancelled disambiguation is
        // observable from the trait surface; pin the contract
        // with side-by-side spawns.
        let rt = TokioRuntime;
        let panic_handle = rt.spawn(async {
            panic!("panic path");
        });
        let cancel_handle = rt.spawn(async {
            tokio::time::sleep(TokioDuration::from_secs(60)).await;
        });
        cancel_handle.abort();
        let panic_outcome: Result<(), RuntimeError> = panic_handle.await;
        let cancel_outcome: Result<(), RuntimeError> = cancel_handle.await;
        assert!(
            matches!(panic_outcome, Err(RuntimeError::JoinFailed { .. })),
            "expected JoinFailed for panic path, got {panic_outcome:?}"
        );
        assert!(
            matches!(cancel_outcome, Err(RuntimeError::JoinCancelled)),
            "expected JoinCancelled for abort path, got {cancel_outcome:?}"
        );
        // Sanity: the two outcomes route to structurally distinct
        // variants — the whole point of the R257 split, preserved
        // by R266's payload-bearing JoinFailed reshape.
        assert!(!matches!(panic_outcome, Err(RuntimeError::JoinCancelled)));
        assert!(!matches!(
            cancel_outcome,
            Err(RuntimeError::JoinFailed { .. })
        ));
    }

    #[tokio::test]
    async fn tokio_runtime_spawn_send_bound_compiles_for_non_unit_output() {
        // The trait's `F::Output: Send + 'static` bound is what
        // turns a buggy spawn (e.g. handing over an Rc) into a
        // compile error rather than a runtime panic. This test
        // pins the positive case: a Send value (String) compiles
        // and round-trips through the handle.
        let rt = TokioRuntime;
        let handle = rt.spawn(async { String::from("payload") });
        // R266 — Result<T, RuntimeError> not PartialEq under alloc.
        assert_eq!(
            handle.await.expect("spawn succeeded"),
            String::from("payload")
        );
    }

    #[tokio::test]
    async fn tokio_time_now_monotonic_ms_is_non_decreasing() {
        let clock = TokioTime::new();
        let t0 = clock.now_monotonic_ms();
        // Yield a few times to let the tokio runtime advance time;
        // the elapsed wall time may still be sub-millisecond, in
        // which case t1 == t0 is acceptable (the contract says
        // "non-decreasing", not strictly increasing).
        tokio::task::yield_now().await;
        let t1 = clock.now_monotonic_ms();
        assert!(
            t1 >= t0,
            "monotonic clock must not run backwards (t0={t0}, t1={t1})"
        );
    }

    #[tokio::test]
    async fn tokio_time_now_monotonic_us_has_the_epoch_of_the_millisecond_reading() {
        let clock = TokioTime::new();
        clock.sleep(5).await;
        let ms = clock.now_monotonic_ms();
        let us = clock.now_monotonic_us();
        // The millisecond reading was taken first, so the microsecond one is at least it; it is
        // finer, so it is not a multiple of 1000 except by chance, which a bound cannot test.
        assert!(
            us >= ms * 1000,
            "the microsecond reading is on the millisecond epoch (ms={ms}, us={us})"
        );
        assert!(
            us < (ms + 1000) * 1000,
            "and not a second ahead of it (ms={ms}, us={us})"
        );
    }

    #[tokio::test]
    async fn tokio_time_sleep_waits_at_least_the_requested_duration() {
        let clock = TokioTime::new();
        let t0 = clock.now_monotonic_ms();
        clock.sleep(50).await;
        let elapsed = clock.now_monotonic_ms() - t0;
        // Allow ~5ms slack for scheduling jitter on busy CI runners.
        assert!(
            elapsed >= 45,
            "sleep(50) should park ≥~45ms (observed {elapsed} ms)",
        );
    }

    #[tokio::test]
    async fn tokio_time_sleep_zero_is_a_yield_not_a_busy_spin() {
        // The trait doc-comment says `ms = 0` is a yield hint;
        // tokio::time::sleep(0) yields cooperatively and returns
        // almost immediately. Bound the wait with a timeout so a
        // regression to busy-spin or to a runtime that
        // pathologically blocks would surface as a hang.
        let clock = TokioTime::default();
        timeout(TokioDuration::from_millis(50), clock.sleep(0))
            .await
            .expect("sleep(0) must resolve promptly (≤50ms)");
    }

    #[tokio::test]
    async fn tokio_runtime_join_handle_composes_into_a_vec() {
        // R256 — pins the design claim documented on the R251
        // Runtime trait: GATs (over the alternative `impl Future`
        // return position) let callers store handles in a Vec
        // because the GAT names the concrete handle type. Without
        // GATs every spawn() return would be an anonymous opaque
        // `impl Future` type that cannot share a slot. This test
        // exercises that batch-spawn pattern end-to-end: spawn N
        // tasks, store handles in a Vec, await each, accumulate
        // outputs. Pattern fundamental for Session's per-subscriber
        // dispatch task fan-out (the textbook payoff cited in the
        // R251 doc-comment).
        let rt = TokioRuntime;
        let mut handles: Vec<<TokioRuntime as Runtime>::JoinHandle<u32>> = Vec::new();
        for i in 0..5_u32 {
            handles.push(rt.spawn(async move { i * 2 }));
        }
        let mut outputs: Vec<u32> = Vec::with_capacity(5);
        for h in handles {
            outputs.push(h.await.expect("spawn must resolve to Ok"));
        }
        assert_eq!(outputs, vec![0, 2, 4, 6, 8]);
    }

    #[tokio::test]
    async fn tokio_runtime_and_time_are_independent_zero_state_handles() {
        // Two independent constructions of TokioRuntime + TokioTime
        // produce values that can be cloned and used concurrently
        // — proving the unit-struct + epoch-bearing-struct shape
        // composes for generic-over-runtime code that needs a
        // `(R, T)` pair.
        let rt = TokioRuntime;
        let clock = TokioTime::new();
        let rt2 = rt;
        let clock2 = clock;

        // R311y624 — SANDWICHED, and the previous shape is why. It read the
        // inner timestamp first and compared it against an outer reading taken
        // AFTER the await, allowing one millisecond of slack
        // (`ts >= clock.now_monotonic_ms().saturating_sub(1)`). That is a race
        // with the scheduler rather than a property of the clock: any pause
        // longer than 1 ms between the two samples fails it, whatever the
        // epochs are. It survived ten consecutive hosted runs and then reddened
        // the macOS leg of run 31321720683 on a commit that touched neither
        // crate — which is exactly how a latent flake presents, and it cost a
        // round's worth of hunting for a portability defect that was not there.
        //
        // The property actually wanted is that BOTH handles read the SAME
        // epoch, and monotonic ordering states it without any tolerance: a
        // reading taken between two others must lie between them. It is also
        // STRICTER than what it replaces — a clock2 with a later epoch fails
        // the lower bound and one with an earlier epoch fails the upper, where
        // the old form could only ever catch the first.
        // The clock is walked forward BEFORE the samples are taken, and that is
        // what gives the sandwich any discriminating power at all. Without it
        // every reading in this test is 0 — the original epoch, a copied one
        // and a freshly constructed one alike — so the assertion holds for any
        // epoch whatsoever. Measured: a probe replacing `clock2` with a brand
        // new `TokioTime::new()` inside the task PASSED until this line existed.
        tokio::time::sleep(TokioDuration::from_millis(5)).await;

        let before = clock.now_monotonic_ms();
        let h = rt2.spawn(async move { clock2.now_monotonic_ms() });
        let ts = h.await.expect("spawn returns Ok");
        let after = clock.now_monotonic_ms();

        assert!(
            before <= ts && ts <= after,
            "a reading from the moved handle must sit inside two from the \
             original, or the two are not sampling one epoch: \
             {before} <= {ts} <= {after}"
        );
    }

    #[tokio::test]
    async fn tokio_time_timeout_completes_within_budget_returns_ok() {
        // R311ac — fast inner future under the budget resolves to
        // Ok(output). The 50ms inner vs 500ms budget gap is wide
        // enough to absorb scheduler jitter on a loaded CI host
        // without flaking; the assertion only pins the success arm,
        // not the elapsed timing.
        let clock = TokioTime::new();
        let result = clock
            .timeout(500, async {
                tokio::time::sleep(TokioDuration::from_millis(50)).await;
                123_u32
            })
            .await;
        assert_eq!(
            result.expect("inner future completes well under the budget"),
            123
        );
    }

    #[tokio::test]
    async fn tokio_time_timeout_budget_elapsed_returns_timeout_elapsed() {
        // R311ac — an inner future that never completes within the budget
        // resolves to Err(TimeoutElapsed). The inner is `pending()` (never
        // ready) rather than a finite sleep, so the elapsed path is
        // DETERMINISTIC: `tokio::time::timeout` polls the inner FIRST, so a
        // finite-sleep inner could WIN under a full-CI process freeze that
        // leaves both the budget timer and the sleep due — returning Ok
        // instead of the elapsed error (the R311y132 Layer C1j load-flake).
        // A never-ready inner can never win that race, so only the 50ms
        // budget can resolve the timeout — Err every run, no wall-clock gap.
        let clock = TokioTime::new();
        let result: Result<u32, TimeoutElapsed> =
            clock.timeout(50, std::future::pending::<u32>()).await;
        assert_eq!(result, Err(TimeoutElapsed));
    }
}

// The unicast items of `SessionRuntime`, named through the trait for the AP profile in every
// build whose session core declares them.
#[cfg(all(test, wz_unicast_runtime_items))]
mod session_runtime_items {
    use super::*;

    /// The entropy draw is the zero-sized OS source, and the action handle one counted pointer.
    /// Turned red (E0046, the build of this test fails) by binding the two items on this crate's
    /// `transport-unicast` again instead of `wz_unicast_runtime_items`, in a build that turns on
    /// the session core's `session-unicast` without it
    /// (`--no-default-features --features transport-qos`).
    #[test]
    fn the_unicast_items_are_bound_where_the_core_declares_them() {
        assert_eq!(
            core::mem::size_of::<<TokioRuntime as SessionRuntime>::EntropyDraw>(),
            0
        );
        assert_eq!(
            core::mem::size_of::<<TokioRuntime as SessionRuntime>::ActionsHandle<TokioTime>>(),
            core::mem::size_of::<usize>()
        );
    }

    /// The bundle of a session of this profile.
    #[cfg(wz_wrap_actions)]
    type Actions = SessionLinkActions<TokioRuntime, TokioTime>;

    /// `wrap_actions` is this runtime's, and hands out the profile's `Arc`. Turned red (the build
    /// of this test fails) by binding `WrapsActions` on this crate's `transport-unicast` again
    /// instead of `wz_wrap_actions`, in the same build.
    #[cfg(wz_wrap_actions)]
    #[test]
    fn wrap_actions_is_bound_where_the_core_declares_it() {
        let _wrap: fn(Actions) -> Result<Arc<Actions>, HeapRefused> =
            <TokioRuntime as WrapsActions>::wrap_actions::<TokioTime>;
    }
}
