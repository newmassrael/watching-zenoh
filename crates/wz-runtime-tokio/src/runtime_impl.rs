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
mod tests {
    use super::*;
    use tokio::time::Duration as TokioDuration;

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
}
