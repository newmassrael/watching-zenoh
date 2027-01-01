// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callback a row of the session's tables owns, and the latch that says when it may be let go
//! (`docs/c-abi-architecture.md`, P11).
//!
//! A row keeps its callback beside the latch its calls are counted on ([`Latched`]). A call of the
//! callback is begun while the tables are held ([`Latched::begin`]), made after they are let go,
//! so the callback may declare and undeclare on the session it is called by, and ended without
//! taking them again ([`RowCall::end`]). Undeclaring the row retires it ([`Latched::retire`]): no
//! call begins after that, and the row is let go of, with its callback, by whoever sees the last
//! call end: the undeclarer when none runs, else the call that ends last. The count of calls
//! running and the retirement are one word kept in the row ([`CallLatch`]): ending a call is one
//! atomic operation and no allocation, or, on a target with no atomic read-modify-write of the
//! word, a count changed with the tables held. The latch is the row's and not its callback's, so
//! every kind of row begins, ends and retires its calls through one body, the kind saying only
//! what a call does.
//!
//! An engine whose calls all run on the thread that holds its tables counts them on a
//! [`LocalLatch`], which has the same rules and no read-modify-write of its word; one whose calls
//! may run on other threads (a read task beside the program's calls) counts them on a
//! [`CallLatch`]. The engine names which by its [`ThreadForm`]. Tables whose callbacks are called
//! only while they are held count nothing ([`NoCalls`]).
//!
//! An undeclaration made on a thread no call of the row runs on waits for the calls that run, as
//! zenoh-pico's undeclare waits on its row's sync group. It says so in the word before it retires
//! the row ([`Latched::join`]), so the call that ends last leaves the row to it and wakes it
//! ([`Finish::Joined`]) instead of letting the row go itself ([`Finish::Last`]): one count on
//! the row, read by the waiter where the row lies, and no table of waits.
//!
//! A heap build's shared Rust closure (`ArcCallback`) is no row's callback: the row's sink is
//! called with the tables held and begins a call on the closure, whose latch is kept in the share
//! each call holds, as the heap tables move their rows.
//!
//! [`Latched`]: crate::row_callback::Latched
//! [`Latched::begin`]: crate::row_callback::Latched::begin
//! [`Latched::retire`]: crate::row_callback::Latched::retire
//! [`Latched::join`]: crate::row_callback::Latched::join
//! [`RowCall::end`]: crate::row_callback::RowCall::end
//! [`CallLatch`]: crate::row_callback::CallLatch
//! [`LocalLatch`]: crate::row_callback::LocalLatch
//! [`NoCalls`]: crate::row_callback::NoCalls
//! [`ThreadForm`]: crate::row_callback::ThreadForm
//! [`Finish::Joined`]: crate::row_callback::Finish::Joined
//! [`Finish::Last`]: crate::row_callback::Finish::Last

use core::ffi::c_void;
use core::ptr::NonNull;

/// Set in a latch once its row is retired.
const RETIRED: u32 = 0x8000_0000;
/// Set in a latch, before its row is retired, by an undeclaration that waits for the calls of it
/// that run ([`CallLatch::join`]): the last of them leaves the row to that undeclaration.
const JOINED: u32 = 0x4000_0000;
/// Set in a latch, while a call of its row runs, by one that finds the row owed a call it may not
/// begin beside that one ([`CallLatch::leave`]): the call that runs answers it as it ends.
const AGAIN: u32 = 0x2000_0000;
/// The count of calls running, below [`AGAIN`].
const CALLS: u32 = !(RETIRED | JOINED | AGAIN);

/// How the end of a call left its row ([`CallLatch::finish`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    /// The row stands, or another call of it still runs.
    Running,
    /// The last call of a row retired with no undeclaration waiting for it: the caller lets the
    /// row go.
    Last,
    /// The last call of a row an undeclaration waits for ([`CallLatch::join`]): the caller wakes
    /// it, and the row is that undeclaration's to let go of, so the caller reads the row no more.
    Joined,
    /// The call of a standing row found owed another while it ran ([`CallLatch::leave`]): the
    /// caller looks for what the row is owed.
    Again,
}

impl Finish {
    /// The end of a call of a row retired or owed another, `before` the latch's word as it ended.
    // Out of line: nearly every call ends on a row that is neither, and each place a call ends laid
    // these out.
    #[cold]
    #[inline(never)]
    fn told(before: u32) -> Self {
        match before & !AGAIN {
            last if last == RETIRED | 1 => Self::Last,
            last if last == RETIRED | JOINED | 1 => Self::Joined,
            _ if before & AGAIN != 0 => Self::Again,
            _ => Self::Running,
        }
    }
}

/// The word a latch counts in, read and changed as one step.
trait Word {
    /// The word now.
    fn load(&self) -> u32;
    /// Set the word to `next(now)` when that is `Some`, as one step: the word before, `Ok` when it
    /// was changed.
    fn update(&self, next: impl FnMut(u32) -> Option<u32>) -> Result<u32, u32>;
}

/// The word where the target has an atomic read-modify-write of it: a call may end with no lock.
#[cfg(target_has_atomic = "32")]
#[derive(Debug, Default)]
struct AtomicWord(crate::atomic::AtomicU32);

#[cfg(target_has_atomic = "32")]
impl Word for AtomicWord {
    #[inline]
    fn load(&self) -> u32 {
        self.0.load(crate::atomic::Ordering::Acquire)
    }

    fn update(&self, next: impl FnMut(u32) -> Option<u32>) -> Result<u32, u32> {
        use crate::atomic::Ordering;
        self.0.try_update(Ordering::AcqRel, Ordering::Acquire, next)
    }
}

/// The word where the target has no atomic read-modify-write of it (ARMv6-M): changed only with
/// the tables held, whose lock is the target's critical section, so every step is one already.
#[cfg(any(not(target_has_atomic = "32"), test))]
#[derive(Debug, Default)]
struct HeldWord(core::cell::Cell<u32>);

#[cfg(any(not(target_has_atomic = "32"), test))]
impl Word for HeldWord {
    #[inline]
    fn load(&self) -> u32 {
        self.0.get()
    }

    fn update(&self, mut next: impl FnMut(u32) -> Option<u32>) -> Result<u32, u32> {
        let now = self.0.get();
        match next(now) {
            Some(changed) => {
                self.0.set(changed);
                Ok(now)
            }
            None => Err(now),
        }
    }
}

/// The word of a latch whose calls all begin, end and retire on one thread ([`LocalLatch`]): read
/// and written as two steps, so a target with no atomic read-modify-write of it needs no lock. An
/// atomic load and store and not a cell, so a row holding it stays `Sync` as the atomic word's
/// row is, and a misuse from two threads miscounts instead of racing.
#[derive(Debug, Default)]
struct LocalWord(core::sync::atomic::AtomicU32);

impl Word for LocalWord {
    #[inline]
    fn load(&self) -> u32 {
        self.0.load(core::sync::atomic::Ordering::Relaxed)
    }

    fn update(&self, mut next: impl FnMut(u32) -> Option<u32>) -> Result<u32, u32> {
        let now = self.load();
        match next(now) {
            Some(changed) => {
                self.0.store(changed, core::sync::atomic::Ordering::Relaxed);
                Ok(now)
            }
            None => Err(now),
        }
    }
}

/// The latch's rules, over either word.
#[derive(Debug, Default)]
struct Counter<W>(W);

impl<W: Word> Counter<W> {
    fn begin(&self) -> bool {
        self.0
            .update(|now| {
                (now & RETIRED == 0 && now & CALLS != CALLS).then_some(now.wrapping_add(1))
            })
            .is_ok()
    }

    fn finish(&self) -> Finish {
        let (Ok(before) | Err(before)) = self.0.update(|now| Some(now.wrapping_sub(1) & !AGAIN));
        // One test for the end of nearly every call.
        if before & (RETIRED | AGAIN) == 0 {
            return Finish::Running;
        }
        Finish::told(before)
    }

    fn end(&self) -> bool {
        self.finish() == Finish::Last
    }

    fn join(&self) {
        let _ = self.0.update(|now| Some(now | JOINED));
    }

    fn running(&self) -> bool {
        self.0.load() & CALLS != 0
    }

    fn leave(&self) -> bool {
        self.0
            .update(|now| (now & CALLS != 0).then_some(now | AGAIN))
            .is_ok()
    }

    fn retire(&self) -> bool {
        self.0
            .update(|now| Some(now | RETIRED))
            .is_ok_and(|before| before & CALLS == 0)
    }

    fn retired(&self) -> bool {
        self.0.load() & RETIRED != 0
    }
}

/// The word of this target.
#[cfg(target_has_atomic = "32")]
type TargetWord = AtomicWord;
/// The word of this target.
#[cfg(not(target_has_atomic = "32"))]
type TargetWord = HeldWord;

/// How many calls of a row's callback run, and whether the row was retired, in one word: atomic
/// where the target has an atomic read-modify-write of it, so a call ends with no lock; else
/// a plain count changed only with the tables held ([`Self::ENDS_HELD`]).
#[derive(Debug, Default)]
pub struct CallLatch(Counter<TargetWord>);

// Each method is inlined across crates: an engine calls them on every delivery, and a call of one
// costs more than its body.
impl CallLatch {
    /// Whether a call is ended with the tables held: on a target with no atomic read-modify-write
    /// of the word, whose count the tables' lock guards.
    pub const ENDS_HELD: bool = cfg!(not(target_has_atomic = "32"));

    /// No call running, not retired.
    pub const fn new() -> Self {
        #[cfg(target_has_atomic = "32")]
        let word = AtomicWord(crate::atomic::AtomicU32::new(0));
        #[cfg(not(target_has_atomic = "32"))]
        let word = HeldWord(core::cell::Cell::new(0));
        Self(Counter(word))
    }

    /// Count one more call: `false` once the row is retired, and past the most calls one word
    /// counts.
    #[inline]
    pub fn begin(&self) -> bool {
        self.0.begin()
    }

    /// Count one call fewer: `true` when it was the last call of a retired row no undeclaration
    /// waits for, whose letting go is then the caller's ([`Finish::Last`]). Called once for each
    /// [`Self::begin`] that returned `true`, with the tables held where [`Self::ENDS_HELD`].
    #[inline]
    pub fn end(&self) -> bool {
        self.0.end()
    }

    /// [`Self::end`], told apart: whether the call was the last of a retired row, and whether an
    /// undeclaration waits for that row ([`Self::join`]).
    #[inline]
    pub fn finish(&self) -> Finish {
        self.0.finish()
    }

    /// Say, with the tables held and before the row is retired, that its undeclaration waits for
    /// the calls of it that run: the last of them then answers [`Finish::Joined`] and leaves the
    /// row in its slot for that undeclaration to let go of, once it reads no call running here
    /// ([`Self::running`]).
    #[inline]
    pub fn join(&self) {
        self.0.join();
    }

    /// Whether a call of the row runs: what a joined undeclaration waits on.
    #[inline]
    pub fn running(&self) -> bool {
        self.0.running()
    }

    /// Leave what the row is owed to the call of it that runs, whose end answers
    /// [`Finish::Again`]: whether one runs. Told in the one step that reads the call running, so
    /// an owed call is left to one that ends after, or is the caller's to begin. Called with the
    /// tables held.
    #[inline]
    pub fn leave(&self) -> bool {
        self.0.leave()
    }

    /// Retire the row: no call begins from here. `true` when no call runs, so the row may be let
    /// go of now; else the call that ends last says so ([`Self::end`]). Called once.
    #[inline]
    pub fn retire(&self) -> bool {
        self.0.retire()
    }

    /// Whether the row is retired, calls of it still running or not: a call begun before the
    /// retirement that has not reached its row yet reads it here, so the latch stays the one
    /// record of whether the row is live.
    #[inline]
    pub fn retired(&self) -> bool {
        self.0.retired()
    }
}

/// The latch of a row whose calls all begin, end and retire on the thread that holds the tables
/// ([`OneThread`]): [`CallLatch`]'s rules over a word read and written in two steps, since no
/// other thread changes it between them.
#[derive(Debug, Default)]
pub struct LocalLatch(Counter<LocalWord>);

// Inlined across crates, as `CallLatch`'s are.
impl LocalLatch {
    /// A call ends with no lock: no other thread changes the word.
    pub const ENDS_HELD: bool = false;

    /// No call running, not retired.
    pub const fn new() -> Self {
        Self(Counter(LocalWord(core::sync::atomic::AtomicU32::new(0))))
    }

    /// As [`CallLatch::begin`].
    #[inline]
    pub fn begin(&self) -> bool {
        self.0.begin()
    }

    /// As [`CallLatch::end`].
    #[inline]
    pub fn end(&self) -> bool {
        self.0.end()
    }

    /// As [`CallLatch::finish`]: never [`Finish::Joined`], as no undeclaration joins a call of
    /// its own thread.
    #[inline]
    pub fn finish(&self) -> Finish {
        self.0.finish()
    }

    /// As [`CallLatch::retire`].
    #[inline]
    pub fn retire(&self) -> bool {
        self.0.retire()
    }

    /// As [`CallLatch::retired`].
    #[inline]
    pub fn retired(&self) -> bool {
        self.0.retired()
    }
}

/// The latch a row's calls are counted on, in either form: what an engine's [`ThreadForm`] names.
pub trait RowLatch: Default {
    /// Whether a call is ended with the tables held.
    const ENDS_HELD: bool;

    /// Whether a call is ever begun on it: `false` for the latch of tables that call their rows'
    /// callbacks only while they are held ([`NoCalls`]).
    const CALLS: bool;

    /// Whether a call may run on another thread than the one that holds the tables
    /// ([`ThreadForm::OTHER_THREADS`]).
    const OTHER_THREADS: bool;

    /// Count one more call: `false` once the row is retired.
    fn begin(&self) -> bool;

    /// Count one call fewer: `true` when it was the last call of a retired row no undeclaration
    /// waits for.
    fn end(&self) -> bool;

    /// Count one call fewer, as [`CallLatch::finish`] tells it.
    fn finish(&self) -> Finish;

    /// Say that the row's undeclaration waits for its calls ([`CallLatch::join`]): the latch it
    /// waits on. `None` where every call runs on the undeclarer's thread, so none is waited for.
    fn join(&self) -> Option<&CallLatch>;

    /// Retire the row: `true` when no call runs, so it may be let go of now.
    fn retire(&self) -> bool;

    /// Whether the row is retired, calls of it still running or not.
    fn retired(&self) -> bool;

    /// Whether a call of the row runs.
    fn running(&self) -> bool;

    /// Leave what the row is owed to the call of it that runs ([`CallLatch::leave`]): whether one
    /// runs.
    fn leave(&self) -> bool;
}

impl RowLatch for CallLatch {
    const ENDS_HELD: bool = CallLatch::ENDS_HELD;
    const CALLS: bool = true;
    const OTHER_THREADS: bool = true;

    #[inline]
    fn begin(&self) -> bool {
        CallLatch::begin(self)
    }

    #[inline]
    fn end(&self) -> bool {
        CallLatch::end(self)
    }

    #[inline]
    fn finish(&self) -> Finish {
        CallLatch::finish(self)
    }

    #[inline]
    fn join(&self) -> Option<&CallLatch> {
        CallLatch::join(self);
        Some(self)
    }

    #[inline]
    fn retire(&self) -> bool {
        CallLatch::retire(self)
    }

    #[inline]
    fn retired(&self) -> bool {
        CallLatch::retired(self)
    }

    #[inline]
    fn running(&self) -> bool {
        CallLatch::running(self)
    }

    #[inline]
    fn leave(&self) -> bool {
        CallLatch::leave(self)
    }
}

impl RowLatch for LocalLatch {
    const ENDS_HELD: bool = LocalLatch::ENDS_HELD;
    const CALLS: bool = true;
    const OTHER_THREADS: bool = false;

    #[inline]
    fn begin(&self) -> bool {
        LocalLatch::begin(self)
    }

    #[inline]
    fn end(&self) -> bool {
        LocalLatch::end(self)
    }

    #[inline]
    fn finish(&self) -> Finish {
        LocalLatch::finish(self)
    }

    #[inline]
    fn join(&self) -> Option<&CallLatch> {
        None
    }

    #[inline]
    fn retire(&self) -> bool {
        LocalLatch::retire(self)
    }

    #[inline]
    fn retired(&self) -> bool {
        LocalLatch::retired(self)
    }

    #[inline]
    fn running(&self) -> bool {
        self.0.running()
    }

    #[inline]
    fn leave(&self) -> bool {
        self.0.leave()
    }
}

/// The latch of tables that call their rows' callbacks only while they are held (a sink a fan
/// hands `&mut`, a row that calls nothing): of no bytes, no call begins on it, and a retired row
/// is let go of at once.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoCalls;

impl RowLatch for NoCalls {
    const ENDS_HELD: bool = false;
    const CALLS: bool = false;
    const OTHER_THREADS: bool = false;

    #[inline]
    fn begin(&self) -> bool {
        false
    }

    #[inline]
    fn end(&self) -> bool {
        false
    }

    #[inline]
    fn finish(&self) -> Finish {
        Finish::Running
    }

    #[inline]
    fn join(&self) -> Option<&CallLatch> {
        None
    }

    #[inline]
    fn retire(&self) -> bool {
        true
    }

    #[inline]
    fn retired(&self) -> bool {
        false
    }

    #[inline]
    fn running(&self) -> bool {
        false
    }

    #[inline]
    fn leave(&self) -> bool {
        false
    }
}

/// How an engine's calls of its rows' callbacks stand to its threads: whether a call may run on a
/// thread other than the one that holds the tables, and so the latch its rows count calls on.
pub trait ThreadForm: 'static {
    /// The latch each row counts its calls on.
    type Latch: RowLatch;

    /// Whether a call may run on another thread than the one undeclaring its row: an
    /// undeclaration then waits for that call to end. Where every call runs on one thread, a call
    /// still running is below the undeclarer on its own stack, and ends as that delivery ends.
    const OTHER_THREADS: bool;
}

/// Calls run on any thread: a read task delivers while the program declares and undeclares.
pub enum Threads {}

impl ThreadForm for Threads {
    type Latch = CallLatch;
    const OTHER_THREADS: bool = true;
}

/// Every call runs on the one thread that steps the session and holds its tables.
pub enum OneThread {}

impl ThreadForm for OneThread {
    type Latch = LocalLatch;
    const OTHER_THREADS: bool = false;
}

/// A row's callback as the tables keep it, beside the latch its row counts its calls on
/// ([`Latched`]): whether a call begins on it at all, and what it is told as its row is retired
/// or numbered. What a call does is the engine's, read off the row the call names ([`RowCall`]).
pub trait RowCallback {
    /// Whether a call is ever begun on a row of this callback: `false` for one the tables call
    /// only while they are held, and for a row that calls nothing, either of which is let go of
    /// as it is retired.
    const CALLED: bool;

    /// Whether a call begins on this row: [`Self::CALLED`], or, for a row of the one table of
    /// entities, its kind's ([`Listener`]).
    #[inline]
    fn called(&self) -> bool {
        Self::CALLED
    }

    /// Told, with the tables held, that the row is retired where it lies, before it leaves its
    /// slot: kept by a callback whose row something lists by where it lies, which takes it off
    /// that list here. Nothing, for the rest.
    #[inline]
    fn retiring(&self) {}

    /// Told, once and before the row is written, the id the tables number its entity by: kept by a
    /// callback that names its entity in what it does (a queryable's replies name it), so the one
    /// numbering of the entity is the one its calls read. Nothing, for the rest.
    #[inline]
    fn numbered(&mut self, _id: crate::wire_id::EntityId) {}
}

/// What a C closure's `drop` is.
pub type CDrop = unsafe extern "C" fn(*mut c_void);

/// A callback the tables call only while they are held (a sink a fan hands `&mut` under the lock),
/// or a row that holds none: no call of it outlives the tables' hold, so its row is let go of when
/// it is undeclared.
macro_rules! called_while_held {
    ($($ty:ty),* $(,)?) => {$(
        impl RowCallback for $ty {
            const CALLED: bool = false;
        }
    )*};
}

called_while_held!(());
#[cfg(feature = "alloc")]
called_while_held!(crate::sink::BoxedSink);
#[cfg(feature = "storage-profile")]
called_while_held!(crate::slot_observer::NoSink);

// A kind a build keeps none of names its callback this type: no row of it is ever made, so the
// variant that would hold one takes no room ([`Listener`]).
impl RowCallback for core::convert::Infallible {
    const CALLED: bool = false;

    fn called(&self) -> bool {
        match *self {}
    }

    fn retiring(&self) {
        match *self {}
    }
}

/// The callback of a row of the session's one table of entities, its kind the variant: a
/// subscriber's, handed samples; a liveliness subscriber's, handed a peer's tokens; the session's
/// own liveliness token, which calls nothing; a queryable's, asked queries; or a matching
/// listener's, told whether its write filter matches. zenoh-pico keeps
/// both subscriber kinds as one subscription row told apart by its kind
/// (`vendor/zenoh-pico/src/session/subscription.c` @
/// `_z_subscription_rc_t _z_register_subscription(_z_session_t *zn, _z_subscriber_kind_t kind`),
/// so one table, one walk and one latch serve them. A build that keeps none of a kind names its
/// type [`core::convert::Infallible`]: the variant takes no room and every arm that reads it is
/// left out of the build.
#[derive(Debug)]
pub enum Listener<
    S,
    L,
    T = core::convert::Infallible,
    Q = core::convert::Infallible,
    M = core::convert::Infallible,
    C = core::convert::Infallible,
> {
    /// A subscriber's.
    Samples(S),
    /// A liveliness subscriber's.
    Tokens(L),
    /// The session's own liveliness token: a callback no call is begun on.
    Token(T),
    /// A queryable's.
    Queries(Q),
    /// A matching listener's.
    Matching(M),
    /// The declaration the subscribers an aggregate includes stand on: told as a subscriber on
    /// the aggregate, it calls nothing and hears nothing.
    #[cfg(feature = "declaration-aggregation")]
    Aggregate,
    /// A row that outlives its callback, of the kind it keeps: one the session's close keeps for
    /// the key a handle reads (`closed-entity-key` = `keep`), or one that went and is held until
    /// every face it was told to took its retraction (`told-rows`). It calls nothing and hears
    /// nothing. Tables that hold no such row name its kind a type of no value ([`OutlivedKind`]).
    Closed(C),
}

/// The kind of a row that outlives its callback ([`Listener::Closed`]), as the tables keep it: the
/// kind itself where a row may, and [`core::convert::Infallible`] where none does, so its variant
/// takes no room and every arm that reads it is left out of the build.
pub trait OutlivedKind: Copy + core::fmt::Debug {
    /// Whether a row of the tables may outlive its callback.
    const HELD: bool;

    /// A row of `kind` as it is kept: `None` where none is.
    fn of(kind: ListenerKind) -> Option<Self>;

    /// The kind kept.
    fn kind(self) -> ListenerKind;
}

impl OutlivedKind for ListenerKind {
    const HELD: bool = true;

    fn of(kind: ListenerKind) -> Option<Self> {
        Some(kind)
    }

    fn kind(self) -> ListenerKind {
        self
    }
}

impl OutlivedKind for core::convert::Infallible {
    const HELD: bool = false;

    fn of(_: ListenerKind) -> Option<Self> {
        None
    }

    fn kind(self) -> ListenerKind {
        match self {}
    }
}

/// The callback a declaration of an entity hands its row, its kind the variant: the kinds of
/// [`Listener`] an entity is declared as. A kind a build declares none of names its type
/// [`core::convert::Infallible`], so its variant cannot be made and every arm that reads it is
/// left out of the build.
#[derive(Debug)]
pub enum EntityCallback<S, L, T, Q> {
    /// A subscriber's.
    Samples(S),
    /// A liveliness subscriber's.
    Tokens(L),
    /// What stands for the session's own liveliness token, which calls nothing.
    Token(T),
    /// A queryable's.
    Queries(Q),
}

impl<S, L, T, Q> EntityCallback<S, L, T, Q> {
    /// The callback as a row of the one table of entities keeps it, a token's made by `token`:
    /// a token `token` refuses is handed back as it was.
    pub fn into_listener<T2, M, C>(
        self,
        token: impl FnOnce(T) -> Result<T2, T>,
    ) -> Result<Listener<S, L, T2, Q, M, C>, Self> {
        Ok(match self {
            Self::Samples(callback) => Listener::Samples(callback),
            Self::Tokens(callback) => Listener::Tokens(callback),
            Self::Token(stands) => Listener::Token(token(stands).map_err(Self::Token)?),
            Self::Queries(callback) => Listener::Queries(callback),
        })
    }

    /// The callback made into another by its kind's maker, handed `with`: what a declaration's
    /// engine makes of the callback the door handed, as the row keeps it. A maker that refuses
    /// hands back `with` and the callback, and the whole is handed back as it was.
    #[allow(clippy::type_complexity)]
    pub fn try_make<W, S2, L2, T2, Q2>(
        self,
        with: W,
        samples: impl FnOnce(W, S) -> Result<S2, (W, S)>,
        tokens: impl FnOnce(W, L) -> Result<L2, (W, L)>,
        token: impl FnOnce(W, T) -> Result<T2, (W, T)>,
        queries: impl FnOnce(W, Q) -> Result<Q2, (W, Q)>,
    ) -> Result<EntityCallback<S2, L2, T2, Q2>, (W, Self)> {
        match self {
            Self::Samples(callback) => samples(with, callback)
                .map(EntityCallback::Samples)
                .map_err(|(with, callback)| (with, Self::Samples(callback))),
            Self::Tokens(callback) => tokens(with, callback)
                .map(EntityCallback::Tokens)
                .map_err(|(with, callback)| (with, Self::Tokens(callback))),
            Self::Token(stands) => token(with, stands)
                .map(EntityCallback::Token)
                .map_err(|(with, stands)| (with, Self::Token(stands))),
            Self::Queries(callback) => queries(with, callback)
                .map(EntityCallback::Queries)
                .map_err(|(with, callback)| (with, Self::Queries(callback))),
        }
    }
}

/// Which kind of entity a row of the session's one table of entities is ([`Listener::kind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerKind {
    /// A subscriber.
    Samples,
    /// A liveliness subscriber.
    Tokens,
    /// The session's own liveliness token.
    Token,
    /// A queryable.
    Queries,
    /// A matching listener.
    Matching,
    /// The declaration an aggregate's subscribers stand on ([`Listener::Aggregate`]).
    #[cfg(feature = "declaration-aggregation")]
    Aggregate,
}

impl ListenerKind {
    /// Whether a write filter's verdict reads the session's rows of this kind: the subscribers a
    /// write may reach at home, and the queryables a query may. It reads no token, no liveliness
    /// subscriber and no matching listener, and an aggregate's row stands for subscribers that are
    /// read themselves.
    pub const fn judges_writes(self) -> bool {
        matches!(self, Self::Samples | Self::Queries)
    }
}

impl<S, L, T, Q, M, C: OutlivedKind> Listener<S, L, T, Q, M, C> {
    /// The row's kind.
    pub fn kind(&self) -> ListenerKind {
        match self {
            Self::Samples(_) => ListenerKind::Samples,
            Self::Tokens(_) => ListenerKind::Tokens,
            Self::Token(_) => ListenerKind::Token,
            Self::Queries(_) => ListenerKind::Queries,
            Self::Matching(_) => ListenerKind::Matching,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => ListenerKind::Aggregate,
            Self::Closed(kind) => kind.kind(),
        }
    }

    /// The row of a token of the session's own just declared, nothing kept in it yet.
    #[inline]
    pub fn new_token() -> Self
    where
        T: Default,
    {
        Self::Token(T::default())
    }

    /// What the row of the session's own token keeps in place of a callback; `None` for a row of
    /// another kind.
    pub fn token(&self) -> Option<&T> {
        match self {
            Self::Token(kept) => Some(kept),
            _ => None,
        }
    }

    /// The subscriber's callback; `None` for a row of another kind.
    pub fn samples(&self) -> Option<&S> {
        match self {
            Self::Samples(callback) => Some(callback),
            Self::Tokens(_) | Self::Token(_) | Self::Queries(_) | Self::Matching(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }

    /// The liveliness subscriber's callback; `None` for a row of another kind.
    pub fn tokens(&self) -> Option<&L> {
        match self {
            Self::Tokens(callback) => Some(callback),
            Self::Samples(_) | Self::Token(_) | Self::Queries(_) | Self::Matching(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }

    /// The queryable's callback; `None` for a row of another kind.
    pub fn queries(&self) -> Option<&Q> {
        match self {
            Self::Queries(callback) => Some(callback),
            Self::Samples(_) | Self::Tokens(_) | Self::Token(_) | Self::Matching(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }

    /// The subscriber's callback, to change; `None` for a row of another kind.
    pub fn samples_mut(&mut self) -> Option<&mut S> {
        match self {
            Self::Samples(callback) => Some(callback),
            Self::Tokens(_) | Self::Token(_) | Self::Queries(_) | Self::Matching(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }

    /// The liveliness subscriber's callback, to change; `None` for a row of another kind.
    pub fn tokens_mut(&mut self) -> Option<&mut L> {
        match self {
            Self::Tokens(callback) => Some(callback),
            Self::Samples(_) | Self::Token(_) | Self::Queries(_) | Self::Matching(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }

    /// The queryable's callback, to change; `None` for a row of another kind.
    pub fn queries_mut(&mut self) -> Option<&mut Q> {
        match self {
            Self::Queries(callback) => Some(callback),
            Self::Samples(_) | Self::Tokens(_) | Self::Token(_) | Self::Matching(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }

    /// The matching listener's callback; `None` for a row of another kind.
    pub fn matching(&self) -> Option<&M> {
        match self {
            Self::Matching(callback) => Some(callback),
            Self::Samples(_) | Self::Tokens(_) | Self::Token(_) | Self::Queries(_) => None,
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => None,
            Self::Closed(_) => None,
        }
    }
}

// A row of the one table of entities is called as its kind's callback says, and told as that
// callback is; its latch is the row's ([`Latched`]), so no kind's arm reaches a latch.
impl<
        S: RowCallback,
        L: RowCallback,
        T: RowCallback,
        Q: RowCallback,
        M: RowCallback,
        C: OutlivedKind,
    > RowCallback for Listener<S, L, T, Q, M, C>
{
    const CALLED: bool = S::CALLED || L::CALLED || T::CALLED || Q::CALLED || M::CALLED;

    #[inline]
    fn called(&self) -> bool {
        match self {
            Self::Samples(callback) => callback.called(),
            Self::Tokens(callback) => callback.called(),
            Self::Token(callback) => callback.called(),
            Self::Queries(callback) => callback.called(),
            Self::Matching(callback) => callback.called(),
            // No call runs on it: its retirer lets it go.
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => false,
            Self::Closed(_) => false,
        }
    }

    #[inline]
    fn retiring(&self) {
        match self {
            Self::Samples(callback) => callback.retiring(),
            Self::Tokens(callback) => callback.retiring(),
            Self::Token(callback) => callback.retiring(),
            Self::Queries(callback) => callback.retiring(),
            Self::Matching(callback) => callback.retiring(),
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => {}
            Self::Closed(_) => {}
        }
    }

    fn numbered(&mut self, id: crate::wire_id::EntityId) {
        match self {
            Self::Samples(callback) => callback.numbered(id),
            Self::Tokens(callback) => callback.numbered(id),
            Self::Token(callback) => callback.numbered(id),
            Self::Queries(callback) => callback.numbered(id),
            Self::Matching(callback) => callback.numbered(id),
            #[cfg(feature = "declaration-aggregation")]
            Self::Aggregate => {}
            Self::Closed(_) => {}
        }
    }
}

/// A row's callback and the latch its calls are counted on, of the type the tables' callbacks
/// name (`RowCallbacks::Latch`): what a row of the one table of entities and a pending get's row
/// keep. Every kind's row begins, ends, retires and joins its calls through this one body, on one
/// word at one offset of the row; the callback says only whether a call begins on it
/// ([`RowCallback::called`]) and what it is told. Read as the callback it adds the latch to, as a
/// value wrapped to be laid out apart is read as itself.
#[derive(Debug)]
pub struct Latched<Cb, Lt> {
    latch: Lt,
    callback: Cb,
}

impl<Cb, Lt: RowLatch> Latched<Cb, Lt> {
    /// `callback`, with no call running.
    #[inline]
    pub fn new(callback: Cb) -> Self {
        Self {
            latch: Lt::default(),
            callback,
        }
    }
}

impl<Cb, Lt> Latched<Cb, Lt> {
    /// Its callback.
    #[inline]
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    #[inline]
    pub fn into_callback(self) -> Cb {
        self.callback
    }

    /// The latch its calls are counted on.
    #[inline]
    pub fn latch(&self) -> &Lt {
        &self.latch
    }
}

impl<Cb, Lt> core::ops::Deref for Latched<Cb, Lt> {
    type Target = Cb;

    #[inline]
    fn deref(&self) -> &Cb {
        &self.callback
    }
}

impl<Cb, Lt> core::ops::DerefMut for Latched<Cb, Lt> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Cb {
        &mut self.callback
    }
}

impl<Cb: RowCallback, Lt: RowLatch> Latched<Cb, Lt> {
    /// Whether a call reads the row where it lies, so a table may hold such rows only where they
    /// never move (a table whose storage is fixed or lent, not one that grows): a call keeps the
    /// row's place alone ([`RowCall`]).
    pub const READS_ROW_IN_PLACE: bool = Lt::CALLS && Cb::CALLED;

    /// Begin a call, with the tables held: `None` for a row no call begins on, once the row is
    /// retired, and past the most calls the latch counts.
    #[inline]
    pub fn begin(&self) -> Option<RowCall<Self>> {
        (Self::READS_ROW_IN_PLACE && self.callback.called() && self.latch.begin())
            .then(|| RowCall(NonNull::from(self)))
    }

    /// Retire the row, with the tables held, its callback told first where the row still lies:
    /// `true` when no call of it runs, so it may be let go of now; else the call that ends last
    /// says so ([`RowCall::end`]).
    #[inline]
    pub fn retire(&self) -> bool {
        self.callback.retiring();
        self.latch.retire()
    }

    /// Say, with the tables held and before the row is retired, that its undeclaration waits for
    /// the calls of it that run, from a thread none of them runs on: the latch it waits on until
    /// no call runs ([`CallLatch::join`]), after which the row is its to let go of. `None` where
    /// every call runs on the undeclarer's thread, or none is begun: the row is let go of by the
    /// call that ends last.
    #[inline]
    pub fn join(&self) -> Option<&CallLatch> {
        self.latch.join()
    }

    /// Whether a call of the row runs now, read with the tables held.
    #[inline]
    pub fn running(&self) -> bool {
        self.latch.running()
    }

    /// Leave what the row is owed to the call of it that runs, with the tables held
    /// ([`CallLatch::leave`]): whether one runs. What a kind whose calls are never to overlap asks
    /// before it begins one (a matching listener's, told each status in turn).
    #[inline]
    pub fn leave(&self) -> bool {
        self.latch.leave()
    }

    /// Whether the row is retired, calls of it still running or not: what a call begun before the
    /// retirement reads before it hands anything.
    #[inline]
    pub fn retired(&self) -> bool {
        self.latch.retired()
    }
}

impl<
        S: RowCallback,
        L: RowCallback,
        T: RowCallback,
        Q: RowCallback,
        M: RowCallback,
        C: OutlivedKind,
        Lt: RowLatch,
    > Latched<Listener<S, L, T, Q, M, C>, Lt>
{
    /// Begin a call of the row as a row of `kind`: `None` for a row of another kind and for one
    /// no call begins on. What a caller whose kind is known, a word of the one table of entities
    /// naming its table, begins a call by.
    #[inline]
    pub fn begin_of(&self, kind: ListenerKind) -> Option<RowCall<Self>> {
        if self.callback.kind() != kind {
            return None;
        }
        self.begin()
    }
}

impl<S, L, T, Q, M, C: OutlivedKind, Lt> Latched<Listener<S, L, T, Q, M, C>, Lt> {
    /// Take the callback out of a row held past it, the row left [`Listener::Closed`] of its kind:
    /// the callback, for the caller to let go of with no lock held. Called once no call of the row
    /// runs, since a call reads the callback where it lies. `None`, and the row as it was, in tables
    /// no row of which outlives its callback.
    pub fn close(&mut self) -> Option<Listener<S, L, T, Q, M, C>> {
        let kind = C::of(self.callback.kind())?;
        Some(core::mem::replace(
            &mut self.callback,
            Listener::Closed(kind),
        ))
    }

    /// Whether the row's callback was taken ([`Self::close`]).
    pub fn closed(&self) -> bool {
        matches!(self.callback, Listener::Closed(_))
    }
}

/// A call begun on a row's latch ([`Latched::begin`]): where the row lies, which keeps it until
/// its last call ended. The one thing a call keeps of its row, so a pin of a table holds one
/// address a call, and the row a last call lets go of is found by that address
/// (`SessionTables::release_entity_over`). Ended once ([`Self::end`]), or its row would keep its
/// slot for good.
#[must_use = "a call is ended, or its row is never let go of"]
pub struct RowCall<Row>(NonNull<Row>);

impl<Row> RowCall<Row> {
    /// Where the row lies: what its last call lets it go by.
    #[inline]
    pub fn place(&self) -> NonNull<u8> {
        self.0.cast()
    }

    /// The row the call was begun on.
    ///
    /// # Safety
    ///
    /// The row lies where the call began until its last call ended, which this one is not yet:
    /// the tables that began it never move a row a call reads in place
    /// ([`Latched::READS_ROW_IN_PLACE`]).
    #[inline]
    pub unsafe fn row(&self) -> &Row {
        // SAFETY: the caller's.
        unsafe { self.0.as_ref() }
    }
}

impl<Row> RowCall<Row> {
    /// The call, begun on a row `outer` keeps as a column of its own, as a call of `outer`: a
    /// row whose calls read more of it than its callback (a get's, [`crate::session_tables::GetRow`])
    /// begins them on the callback's latch and names the whole row.
    #[inline]
    pub(crate) fn within<Outer>(self, outer: &Outer) -> RowCall<Outer> {
        debug_assert!({
            let start = core::ptr::from_ref(outer).cast::<u8>();
            let at = self.0.as_ptr().cast::<u8>().cast_const();
            start <= at && at < start.wrapping_add(core::mem::size_of::<Outer>())
        });
        RowCall(NonNull::from(outer))
    }
}

/// A row whose calls are counted on one latch where it lies: a [`Latched`] callback, or a row
/// that keeps one as a column and whose calls name the whole row. What a call begun on the row
/// ends on ([`RowCall::end`]).
pub trait LatchedRow {
    /// The latch its calls are counted on.
    type Latch: RowLatch;

    /// That latch, where the row lies.
    fn latch(&self) -> &Self::Latch;
}

impl<Cb, Lt: RowLatch> LatchedRow for Latched<Cb, Lt> {
    type Latch = Lt;

    #[inline]
    fn latch(&self) -> &Lt {
        &self.latch
    }
}

impl<Row: LatchedRow> RowCall<Row> {
    /// End the call: `true` when it was the last call of a retired row no undeclaration waits
    /// for, which the caller then takes out of its table by its place and lets go of.
    ///
    /// # Safety
    ///
    /// As [`Self::row`]; where [`RowLatch::ENDS_HELD`] the tables are held, as they were at the
    /// begin.
    #[inline]
    pub unsafe fn end(self) -> bool {
        // SAFETY: the caller's.
        unsafe { self.0.as_ref() }.latch().end()
    }

    /// [`Self::end`], told apart ([`Finish`]): whether the call was the last of a retired row,
    /// and whether an undeclaration waits for that row.
    ///
    /// # Safety
    ///
    /// As [`Self::end`].
    #[inline]
    pub unsafe fn finish(self) -> Finish {
        // SAFETY: the caller's.
        unsafe { self.0.as_ref() }.latch().finish()
    }
}

/// The three values of a C closure (`call`, `context`, `drop`), held by a row where it lies, beside
/// the latch of its calls ([`Latched`]): the form a C program's callback takes in the tables, with
/// no allocation. `Call` is the door's function pointer type, called by the door with arguments of
/// its ABI; `drop(context)` runs once, when the row is let go of, after its last call.
///
/// Neither `Send` nor `Sync`: whether a C program's context may be used from another thread is
/// the program's, so a door that hands a closure to the tables of several threads wraps it in a
/// type of its own and states why that is sound.
pub struct CClosure<Call: Copy> {
    call: Call,
    context: *mut c_void,
    drop: Option<CDrop>,
}

impl<Call: Copy> CClosure<Call> {
    /// The closure `call`, `context`, `drop`.
    ///
    /// # Safety
    ///
    /// `call` and `drop` may be called with `context`, the first from any call the tables begin
    /// and the second once, after every call: what the program's closure promises.
    pub const unsafe fn new(call: Call, context: *mut c_void, drop: Option<CDrop>) -> Self {
        Self {
            call,
            context,
            drop,
        }
    }

    /// What the door calls.
    pub fn call(&self) -> Call {
        self.call
    }

    /// What it is called with.
    pub fn context(&self) -> *mut c_void {
        self.context
    }
}

impl<Call: Copy> Drop for CClosure<Call> {
    fn drop(&mut self) {
        if let Some(drop) = self.drop.take() {
            // SAFETY: `new`'s contract: `drop` is called once, with `context`, after every call;
            // the row this closure is in is let go of only after its last call ended.
            unsafe { drop(self.context) };
        }
    }
}

// A call reads the closure where its row lies.
impl<Call: Copy> RowCallback for CClosure<Call> {
    const CALLED: bool = true;
}

/// A Rust closure and the latch of its calls, shared with every call of it: the form a callback of
/// a heap build takes, whose table may move its rows while a call runs. No row's callback: the row's
/// sink, called with the tables held, begins a call on it ([`Self::begin`]), so its latch counts
/// the closure's calls and lies in the share each call holds.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub struct ArcCallback<F>(alloc::sync::Arc<Shared<F>>);

/// What an [`ArcCallback`] and its calls share.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub struct Shared<F> {
    latch: CallLatch,
    callback: F,
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<F> Shared<F> {
    /// The closure.
    pub fn callback(&self) -> &F {
        &self.callback
    }

    /// Whether the row was retired, calls of it still running or not: a call begun before the
    /// retirement and made after the lock that began it reads it here before it hands anything.
    #[inline]
    pub fn retired(&self) -> bool {
        self.latch.retired()
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<F> ArcCallback<F> {
    /// `callback`, with no call running.
    pub fn new(callback: F) -> Self {
        Self(alloc::sync::Arc::new(Shared {
            latch: CallLatch::new(),
            callback,
        }))
    }
}

/// Another handle on the same closure and latch: the row keeps one and the entity's holder the
/// other, so either retires the row, and each call begun on one is counted on both.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<F> Clone for ArcCallback<F> {
    fn clone(&self) -> Self {
        Self(alloc::sync::Arc::clone(&self.0))
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<F> ArcCallback<F> {
    /// A handle that keeps neither the closure nor its latch alive ([`WeakCallback`]).
    pub fn downgrade(&self) -> WeakCallback<F> {
        WeakCallback(alloc::sync::Arc::downgrade(&self.0))
    }
}

/// A handle on an [`ArcCallback`] that keeps neither its closure nor its latch alive: what a call
/// owed for a later time holds, so the closure is let go of with the row and the entity's holder
/// and not with the last of the calls nobody has begun yet.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
pub struct WeakCallback<F>(alloc::sync::Weak<Shared<F>>);

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<F> WeakCallback<F> {
    /// Begin a call: `None` once every handle on the closure is gone or the row is retired. The
    /// call is ended as one [`ArcCallback::begin`] began ([`ArcCallback::end`]).
    pub fn begin(&self) -> Option<alloc::sync::Arc<Shared<F>>> {
        let shared = self.0.upgrade()?;
        shared.latch.begin().then_some(shared)
    }
}

#[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
impl<F> ArcCallback<F> {
    /// Begin a call: the share it holds, the closure and the latch it ends on; `None` once the
    /// closure is retired.
    pub fn begin(&self) -> Option<alloc::sync::Arc<Shared<F>>> {
        self.0
            .latch
            .begin()
            .then(|| alloc::sync::Arc::clone(&self.0))
    }

    /// End `call`, begun by [`Self::begin`] or a weak handle's: `true` when it was the last call
    /// of a retired closure. The call holds the share, so no row is read.
    pub fn end(call: alloc::sync::Arc<Shared<F>>) -> bool {
        call.latch.end()
    }

    /// Retire the closure: no call begins from here. `true` when no call of it runs.
    pub fn retire(&self) -> bool {
        self.0.latch.retire()
    }

    /// Whether a call of the closure runs.
    pub fn running(&self) -> bool {
        self.0.latch.running()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// End `call`, begun on a row that has not moved since.
    fn ended<Cb, Lt: RowLatch>(call: RowCall<Latched<Cb, Lt>>) -> bool {
        // SAFETY: every row these tests end a call of stays where it was when the call began.
        unsafe { call.end() }
    }

    /// A callback a call begins on, tagged so a test tells the kinds apart.
    #[derive(Default)]
    struct Tagged {
        tag: u8,
    }

    impl RowCallback for Tagged {
        const CALLED: bool = true;
    }

    /// A row of the one table of entities whose calls a latch of one thread counts.
    type Row<S, L, T = core::convert::Infallible, Q = core::convert::Infallible> =
        Latched<Listener<S, L, T, Q>, LocalLatch>;

    /// The kind of the row a call was begun on.
    fn kind_of<S: RowCallback, L: RowCallback, T: RowCallback, Q: RowCallback>(
        call: &RowCall<Row<S, L, T, Q>>,
    ) -> ListenerKind {
        // SAFETY: the row stays where the call began.
        unsafe { call.row() }.kind()
    }

    /// A row of either kind of the one table of subscribers begins, ends and retires each call on
    /// the row's latch, and its call names its row. The CONTROL is the subscriber's row, whose
    /// callback is read as a subscriber's. Turned red by a call that names another row, or a
    /// retire that reads another word than the one its calls begin on.
    #[test]
    fn a_listener_calls_and_retires_on_its_own_row_alone() {
        let samples = Row::<Tagged, Tagged>::new(Listener::Samples(Tagged { tag: 1 }));
        let tokens = Row::<Tagged, Tagged>::new(Listener::Tokens(Tagged { tag: 2 }));
        assert_eq!(
            samples.samples().map(|callback| callback.tag),
            Some(1),
            "CONTROL: a subscriber's row holds a subscriber's callback"
        );
        assert!(samples.tokens().is_none());
        assert_eq!(tokens.tokens().map(|callback| callback.tag), Some(2));
        assert!(tokens.samples().is_none());
        let call = tokens.begin().expect("a live row begins a call");
        assert_eq!(call.place(), NonNull::from(&tokens).cast());
        assert_eq!(
            kind_of(&call),
            ListenerKind::Tokens,
            "a liveliness subscriber's call reads its row"
        );
        assert!(!tokens.retire(), "its call runs: not the retirer's");
        assert!(tokens.retired() && tokens.running());
        assert!(tokens.begin().is_none(), "a retired row begins no call");
        assert!(ended(call), "the last call of a retired row lets it go");
        assert!(!tokens.running());
        assert!(
            samples.retire(),
            "no call ran on the subscriber's row: its retirer lets it go"
        );
    }

    /// A row begun as its own kind begins a call on it, and begun as any other kind begins none,
    /// its latch left as it was. The CONTROL is each row begun as its own kind. Turned red by a
    /// begin that reads the row's variant and not the kind it is asked as, or that counts a call
    /// on a row it begins none of.
    #[test]
    fn a_row_begun_as_another_kind_begins_no_call() {
        let kinds = [
            ListenerKind::Samples,
            ListenerKind::Tokens,
            ListenerKind::Token,
            ListenerKind::Queries,
        ];
        let rows = [
            Row::<Tagged, Tagged, Tagged, Tagged>::new(Listener::Samples(Tagged::default())),
            Row::new(Listener::Tokens(Tagged::default())),
            Row::new(Listener::Token(Tagged::default())),
            Row::new(Listener::Queries(Tagged::default())),
        ];
        for row in &rows {
            for kind in kinds {
                if kind == row.kind() {
                    continue;
                }
                assert!(row.begin_of(kind).is_none(), "{:?} as {kind:?}", row.kind());
                assert!(!row.running(), "no call counted for {kind:?}");
            }
            let call = row
                .begin_of(row.kind())
                .expect("CONTROL: a live row begun as its own kind");
            assert_eq!(kind_of(&call), row.kind(), "the call names its row");
            assert!(!row.retire(), "its call runs");
            assert!(ended(call));
        }
    }

    /// Every kind's row counts its calls on the one latch the row keeps, at one place of the row:
    /// a call begun on a queryable's row and one on a subscriber's are each counted on its own
    /// row's word, which retires, joins and lets the row go alike. The CONTROL is the
    /// subscriber's row. Turned red by a kind whose calls count on a word of its callback's, or a
    /// row whose latch lies at another place for another kind.
    #[test]
    fn every_kind_counts_its_calls_on_the_rows_one_latch() {
        type Threads4 = Latched<Listener<Tagged, Tagged, Tagged, Tagged>, CallLatch>;
        let rows = [
            Threads4::new(Listener::Samples(Tagged { tag: 1 })),
            Threads4::new(Listener::Queries(Tagged { tag: 4 })),
            Threads4::new(Listener::Tokens(Tagged { tag: 2 })),
        ];
        for row in &rows {
            let latch = core::ptr::from_ref(row.latch()).cast::<u8>();
            let at = core::ptr::from_ref(row).cast::<u8>();
            assert_eq!(
                // SAFETY: both point into the one row.
                unsafe { latch.offset_from(at) },
                core::mem::offset_of!(Threads4, latch) as isize,
                "{:?}'s latch lies where every kind's does",
                row.kind()
            );
            let call = row.begin().expect("CONTROL: a live row begins a call");
            assert!(row.latch().running(), "counted on the row's latch");
            assert!(row.join().is_some(), "the row's latch is joined");
            assert!(!row.retire(), "its call runs: not the retirer's");
            assert!(row.latch().retired());
            // SAFETY: the row has not moved, and the call ends once.
            assert_eq!(unsafe { call.finish() }, Finish::Joined);
            assert!(!row.running(), "the joiner reads no call running");
        }
    }

    /// A row that calls nothing (the session's own token) begins no call even on a latch that
    /// counts calls, and is let go of by its retirer; tables whose rows are called while held
    /// count nothing and let every row go at its retirement. The CONTROL is a subscriber's row on
    /// the counting latch. Turned red by a begin that counts a call on a token's row, or a latch
    /// of no calls that keeps a retired row.
    #[test]
    fn a_row_that_calls_nothing_is_let_go_at_its_retirement() {
        let samples = Row::<Tagged, Tagged, ()>::new(Listener::Samples(Tagged::default()));
        let call = samples
            .begin()
            .expect("CONTROL: a subscriber's row begins a call");
        assert!(!ended(call), "a live row is let go of by nobody");
        let token = Row::<Tagged, Tagged, ()>::new(Listener::Token(()));
        assert!(token.begin().is_none(), "the token's row begins no call");
        assert!(!token.running());
        assert!(token.retire(), "no call runs: its retirer lets it go");

        let held =
            Latched::<Listener<Tagged, Tagged>, NoCalls>::new(Listener::Samples(Tagged::default()));
        assert!(held.begin().is_none(), "no call begins on a latch of none");
        assert!(held.join().is_none());
        assert!(held.retire(), "its retirer lets it go");
        assert_eq!(core::mem::size_of::<NoCalls>(), 0, "a latch of no bytes");
    }

    /// Whether a call of a row of `Cb` on `Lt` reads its row where it lies.
    fn reads_in_place<Cb: RowCallback, Lt: RowLatch>() -> bool {
        Latched::<Cb, Lt>::READS_ROW_IN_PLACE
    }

    /// A row of the one table of subscribers in a build that keeps no liveliness subscriber takes
    /// the room of a subscriber's callback alone, and its calls read the row in place as that
    /// callback's do. A build with `declaration-aggregation` keeps the aggregate's variant, which
    /// holds nothing, beside it: the room of an `Option` of the callback. Turned red by a
    /// `Listener` laid out with a tag the absent kind does not need, or by its
    /// `READS_ROW_IN_PLACE` dropping either kind's half or the latch's.
    #[test]
    fn a_listener_of_a_kind_the_build_keeps_none_of_is_its_other_kind_alone() {
        assert!(
            reads_in_place::<Listener<Tagged, core::convert::Infallible>, LocalLatch>(),
            "a subscriber's callback that is called makes the row's calls read it in place"
        );
        assert!(reads_in_place::<
            Listener<core::convert::Infallible, Tagged>,
            LocalLatch,
        >());
        assert!(!reads_in_place::<
            Listener<core::convert::Infallible, core::convert::Infallible>,
            LocalLatch,
        >());
        assert!(
            !reads_in_place::<Listener<Tagged, core::convert::Infallible>, NoCalls>(),
            "a latch of no calls reads no row"
        );
        // Its tables hold no row past its callback, so that variant takes no room either; an
        // aggregate's, of no payload, takes the niche or the tag an `Option` of the kind would.
        let alone = if cfg!(feature = "declaration-aggregation") {
            core::mem::size_of::<Option<Tagged>>()
        } else {
            core::mem::size_of::<Tagged>()
        };
        assert_eq!(
            core::mem::size_of::<Listener<Tagged, core::convert::Infallible>>(),
            alone,
            "the absent kind's variant takes no room"
        );
    }

    /// A row closed keeps its kind and hands its callback back once, where its tables hold a row past
    /// its callback; where they hold none, no row is closed and the callback stays. Turned red by a
    /// close that loses the kind, or by one that takes the callback where nothing holds the row.
    #[test]
    fn a_row_is_closed_only_where_its_tables_hold_one_past_its_callback() {
        type Row<O> = Latched<
            Listener<
                Tagged,
                Tagged,
                core::convert::Infallible,
                Tagged,
                core::convert::Infallible,
                O,
            >,
            LocalLatch,
        >;
        const { assert!(ListenerKind::HELD && !core::convert::Infallible::HELD) };

        let mut held = Row::<ListenerKind>::new(Listener::Queries(Tagged::default()));
        assert!(!held.closed());
        assert!(matches!(held.close(), Some(Listener::Queries(_))));
        assert!(held.closed() && held.queries().is_none());
        assert_eq!(held.kind(), ListenerKind::Queries);

        let mut alone = Row::<core::convert::Infallible>::new(Listener::Queries(Tagged::default()));
        assert!(alone.close().is_none());
        assert!(!alone.closed() && alone.queries().is_some());
    }

    /// A retired latch begins no call, and exactly one party is told it may let the row go: the
    /// retirer when no call ran, else the call that ends last. The same rules over the atomic word
    /// and the held one.
    fn the_last_to_leave_a_retired_row_lets_it_go<W: Word + Default>() {
        let idle = Counter::<W>::default();
        assert!(!idle.retired(), "a new row is live");
        assert!(idle.retire(), "no call runs: the retirer lets it go");
        assert!(idle.retired() && !idle.running());
        assert!(!idle.begin(), "a retired row begins no call");

        let busy = Counter::<W>::default();
        assert!(busy.begin() && busy.begin());
        assert!(!busy.retire(), "two calls run: not the retirer's");
        assert!(busy.retired(), "retired while its calls still run");
        assert!(busy.running());
        assert!(!busy.end(), "one call still runs");
        assert!(busy.end(), "the last call of a retired row lets it go");
        assert!(!busy.running());

        let live = Counter::<W>::default();
        assert!(live.begin());
        assert!(!live.retired(), "a call running does not retire the row");
        assert!(!live.end(), "a live row is let go of by nobody");
    }

    #[cfg(target_has_atomic = "32")]
    #[test]
    fn the_atomic_latch_lets_a_retired_row_go_at_its_last_call() {
        the_last_to_leave_a_retired_row_lets_it_go::<AtomicWord>();
    }

    #[test]
    fn the_held_latch_lets_a_retired_row_go_at_its_last_call() {
        the_last_to_leave_a_retired_row_lets_it_go::<HeldWord>();
    }

    /// Each form's latch, through the trait an engine reaches it by: a retired row begins no call,
    /// and the one told to let it go is the retirer when no call ran, else the call that ends last.
    fn a_forms_latch_lets_a_retired_row_go_at_its_last_call<F: ThreadForm>() {
        let idle = F::Latch::default();
        assert!(idle.retire(), "no call runs: the retirer lets it go");
        assert!(idle.retired() && !idle.running());
        assert!(!idle.begin(), "a retired row begins no call");

        let busy = F::Latch::default();
        assert!(busy.begin() && busy.begin(), "a call inside a call");
        assert!(!busy.retire(), "two calls run: not the retirer's");
        assert!(busy.retired() && busy.running());
        assert!(
            !busy.begin(),
            "retired: no call begins inside the ones that run"
        );
        assert!(!busy.end(), "the inner call ends, the outer one runs");
        assert!(busy.end(), "the outer call ends last and lets the row go");
        assert!(!busy.running());

        let live = F::Latch::default();
        assert!(live.begin());
        assert!(!live.end(), "a live row is let go of by nobody");
        assert!(!live.retired());
    }

    /// A row an undeclaration joined before retiring it is left to that undeclaration by the call
    /// that ends last: that call reads [`Finish::Joined`], the row is no walk's to take, and the
    /// joiner reads no call running once it ended. Over the atomic word and the held one. The
    /// CONTROL is a row retired unjoined, whose last call lets it go itself. Turned red by an end
    /// that reads the joined bit as a call.
    fn a_joined_rows_last_call_leaves_it_to_its_joiner<W: Word + Default>() {
        let joined = Counter::<W>::default();
        assert!(joined.begin() && joined.begin());
        joined.join();
        assert!(joined.running(), "two calls run");
        assert!(!joined.retired(), "a join alone retires nothing");
        assert!(!joined.retire(), "two calls run: not the retirer's");
        assert!(!joined.begin(), "a retired row begins no call");
        assert_eq!(joined.finish(), Finish::Running, "one call still runs");
        assert!(joined.running());
        assert_eq!(
            joined.finish(),
            Finish::Joined,
            "the last call leaves the row to the joiner"
        );
        assert!(!joined.running(), "the joiner reads no call running");

        let unjoined = Counter::<W>::default();
        assert!(unjoined.begin());
        assert!(!unjoined.retire());
        assert_eq!(
            unjoined.finish(),
            Finish::Last,
            "CONTROL: unjoined, the last call lets the row go"
        );
        assert!(!unjoined.running());

        let live = Counter::<W>::default();
        assert!(live.begin());
        live.join();
        assert_eq!(
            live.finish(),
            Finish::Running,
            "a joined row not yet retired is let go of by nobody"
        );
        assert!(
            live.begin(),
            "joined but not retired, it still begins calls"
        );
    }

    #[cfg(target_has_atomic = "32")]
    #[test]
    fn the_atomic_latch_leaves_a_joined_row_to_its_joiner() {
        a_joined_rows_last_call_leaves_it_to_its_joiner::<AtomicWord>();
    }

    #[test]
    fn the_held_latch_leaves_a_joined_row_to_its_joiner() {
        a_joined_rows_last_call_leaves_it_to_its_joiner::<HeldWord>();
    }

    /// A call owed while one runs is left to that one, whose end alone answers it, once; one owed
    /// with none running is the asker's to begin. A row retired meanwhile ends as one left nothing.
    /// Turned red by a word left after its call ended, by an end that reads it as a call, or by a
    /// retired row's last call that answers it.
    fn a_call_owed_while_one_runs_is_answered_by_its_end<W: Word + Default>() {
        let row = Counter::<W>::default();
        assert!(!row.leave(), "none runs: the asker's to begin");
        assert!(row.begin());
        assert_eq!(row.finish(), Finish::Running, "CONTROL: left nothing");
        assert!(row.begin());
        assert!(row.leave() && row.leave(), "one runs");
        assert!(row.running() && !row.retired());
        assert_eq!(row.finish(), Finish::Again);
        assert!(!row.running() && !row.leave());
        assert!(row.begin());
        assert_eq!(row.finish(), Finish::Running, "answered once");
        for (join, end) in [(false, Finish::Last), (true, Finish::Joined)] {
            let gone = Counter::<W>::default();
            assert!(gone.begin() && gone.leave());
            if join {
                gone.join();
            }
            assert!(!gone.retire(), "its call runs");
            assert_eq!(gone.finish(), end);
            assert!(gone.retired() && !gone.running());
        }
    }

    #[cfg(target_has_atomic = "32")]
    #[test]
    fn the_atomic_latch_answers_a_call_owed_while_one_runs() {
        a_call_owed_while_one_runs_is_answered_by_its_end::<AtomicWord>();
    }

    #[test]
    fn the_held_and_the_local_latch_answer_a_call_owed_while_one_runs() {
        a_call_owed_while_one_runs_is_answered_by_its_end::<HeldWord>();
        a_call_owed_while_one_runs_is_answered_by_its_end::<LocalWord>();
        assert!(!RowLatch::leave(&NoCalls), "no call runs on it");
    }

    /// Only the latch of threads is joined: one thread's undeclaration never waits for a call, its
    /// own being lower on its stack, so its latch hands no joiner a latch and its last call lets
    /// the row go. Turned red by a local latch that answers a join.
    #[test]
    fn only_the_latch_of_threads_is_joined() {
        let threads = CallLatch::new();
        assert!(threads.begin());
        assert!(RowLatch::join(&threads).is_some());
        assert!(!threads.retire());
        assert_eq!(threads.finish(), Finish::Joined);

        let one = LocalLatch::new();
        assert!(one.begin());
        assert!(
            RowLatch::join(&one).is_none(),
            "no undeclaration of one thread waits"
        );
        assert!(!one.retire());
        assert_eq!(one.finish(), Finish::Last, "its last call lets the row go");
    }

    #[test]
    fn both_forms_let_a_retired_row_go_at_its_last_call() {
        a_forms_latch_lets_a_retired_row_go_at_its_last_call::<Threads>();
        a_forms_latch_lets_a_retired_row_go_at_its_last_call::<OneThread>();
    }

    /// Only the form of many threads waits for a call another thread runs; the latch of one
    /// thread ends a call with no lock.
    #[test]
    fn only_the_form_of_threads_waits_for_another_thread() {
        const { assert!(<Threads as ThreadForm>::OTHER_THREADS) };
        const { assert!(!<OneThread as ThreadForm>::OTHER_THREADS) };
        const { assert!(!<LocalLatch as RowLatch>::ENDS_HELD) };
        assert!(LocalLatch::new().begin(), "a new local latch begins a call");
    }

    /// The C form is read by a call where its row lies, its `call` and `context`, and runs
    /// `drop(context)` once, when its row is let go of, after its last call.
    #[test]
    fn a_c_closure_is_called_with_its_context_and_dropped_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn count(_context: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let mut context = 7u8;
        let context = core::ptr::addr_of_mut!(context).cast::<c_void>();
        // SAFETY: `count` reads nothing through the context, and the call is a number.
        let row = Latched::<_, CallLatch>::new(unsafe { CClosure::new(3u8, context, Some(count)) });
        let call = row.begin().expect("live");
        // SAFETY: the row stays where the call began.
        let closure = unsafe { call.row() };
        assert_eq!((closure.call(), closure.context()), (3, context));
        assert!(!row.retire(), "a call runs");
        assert!(row.begin().is_none());
        assert!(row.running(), "retired, its call still runs");
        assert!(ended(call));
        assert!(!row.running(), "its last call ended");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "dropped only when let go of"
        );
        drop(row);
        assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    }

    /// The Rust form's call holds the closure itself, so the row may move while it runs.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[test]
    fn a_rust_closures_call_holds_the_closure() {
        let row = ArcCallback::new(|x: u32| x + 1);
        let call = row.begin().expect("live");
        let moved = row;
        assert_eq!((call.callback())(1), 2);
        assert!(!moved.retire());
        assert!(moved.running());
        assert!(ArcCallback::end(call));
        assert!(!moved.running());
    }

    /// A weak handle begins a call while the row stands, none once it is retired, and none once
    /// every handle on the closure is gone, whose closure it does not keep alive.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[test]
    fn a_weak_rust_closure_begins_a_call_only_while_its_row_stands() {
        let row = ArcCallback::new(|x: u32| x + 1);
        let weak = row.downgrade();
        let call = weak.begin().expect("the row stands");
        assert_eq!((call.callback())(1), 2);
        assert!(!ArcCallback::end(call), "a live row is let go of by nobody");
        assert!(row.retire(), "no call runs");
        assert!(weak.begin().is_none(), "a retired row begins no call");

        let gone = ArcCallback::new(|x: u32| x);
        let weak = gone.downgrade();
        drop(gone);
        assert!(
            weak.begin().is_none(),
            "every handle is gone, and the closure with them"
        );
    }

    /// A clone of the Rust form names the same row: a call begun on one is counted on the other,
    /// the other retires it, and a call that runs reads the retirement before it hands anything.
    #[cfg(all(feature = "alloc", target_has_atomic = "ptr"))]
    #[test]
    fn a_clone_of_a_rust_closure_retires_the_same_row() {
        let row = ArcCallback::new(|x: u32| x * 2);
        let holder = row.clone();
        let call = row.begin().expect("live");
        assert!(!call.retired(), "nothing retired the row yet");
        assert!(!holder.retire(), "a call begun on the row's handle runs");
        assert!(call.retired(), "the running call reads the retirement");
        assert!(row.begin().is_none(), "retired through either handle");
        assert!(row.running());
        assert!(ArcCallback::end(call));
        assert!(!holder.running(), "the call ended on one is ended on both");
    }
}
