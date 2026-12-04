// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ONE cancellation token both C ABIs hand out, and the fan a get registers on it.
//!
//! ## Why it lives here
//!
//! Both upstreams cancel in the same shape, which is what makes one model the right answer rather
//! than a convenience:
//!
//! * zenoh (the Rust the zenoh-c ABI wraps): `cancel` takes the handler set,
//!   runs it, then waits on a sync group every registered query holds a
//!   notifier of until that query's callback is dropped
//!   (`zenoh/src/api/cancellation.rs` @ `Ok(_) => self.sync_group.wait(),`);
//!   a query registers its handler and notifier, and the callback's drop
//!   releases both
//!   (`zenoh/src/api/session.rs` @ `ct.remove_on_cancel_handler(handler_id);`).
//! * zenoh-pico: `_z_cancellation_token_cancel` runs the handlers, then
//!   `_z_sync_group_wait`s
//!   (`vendor/zenoh-pico/src/session/cancellation.c` @ `_z_sync_group_wait(&ct->_sync_group);`).
//!
//! It is the port's and not an engine's: an ABI hands the token out, and the engine that issues
//! a get is told which fan each leg belongs to, whichever engine that is.
//!
//! ## The contract
//!
//! * A get's registration IS its [`CancellableFan`]: [`CancellableFan::register`] links the fan
//!   into its token's list, so registering takes no memory, and the fan lies wherever the get
//!   keeps it (a place of the session's, or a value of the caller's). Registering is refused once
//!   a cancel has STARTED, so a query issued with an already-cancelled token fails instead of
//!   running uncancellably (upstream's "Query was cancelled" / `Z_ERR_CANCELLED`).
//! * The fan is dropped when the get is over by any route (completed, timed out, its face lost,
//!   cancelled), after its callbacks: its drop unlinks it and leaves the token's sync group.
//! * [`CancellationToken::cancel`] takes each linked fan off the list under the token's lock and
//!   cancels it with no lock held (the engine's cancel drops a pending leg, whose callback's drop
//!   runs the C `drop(context)`, and a C callback may re-enter the session), then blocks until
//!   every registered fan has been dropped. A concurrent second `cancel` waits for the first's
//!   cancels as well as the fans.
//! * A fan cancels its get through ONE engine canceller ([`FanCanceller`]), which the engine
//!   attaches once it has issued the get ([`CancellableFan::attach`]), naming the fan by the key
//!   it will know the get by ([`FanKey`]): the get's own row where the engine keeps one, so the
//!   fan names its get and the get names no fan; no leg carries an undo of its own. A fan
//!   cancelled before the engine attached refuses the attachment, and the engine then ends what
//!   it issued itself and issues nothing further.
//! * [`CancellationToken::is_cancelled`] is true once the fans have been cancelled, which is
//!   upstream zenoh's `cancel_result.get().is_some()`.
//!
//! ## What a cancelled query's CALLER must not do
//!
//! Call `cancel` from inside the very callback it would wait for: the wait
//! cannot finish while that callback is running. Upstream has the same
//! property (its wait is on the same notifier), and it is named here rather
//! than guarded because a guard would need to know which thread is inside
//! which callback. A caller that knows it may be inside one, or under a lock
//! the gets' calls take, cancels with
//! [`CancellationToken::cancel_without_waiting`], and the fans are dropped as
//! those calls end.
//!
//! ## Where it builds
//!
//! Wherever the port does. The token BLOCKS: its cancel waits until every
//! registration is dropped, on the port's condition variable ([`wz_platform::os`]):
//! `std`'s on a host, the host's own calls' in a host library without `std`,
//! an MCU kernel's in an image. The fan only takes a lock ([`wz_platform::sync::Lock`]).

use core::cell::UnsafeCell;
use core::ptr::{addr_of_mut, NonNull};

#[cfg(any(
    all(test, feature = "std"),
    all(not(feature = "std"), not(feature = "os-sys"))
))]
use crate::lodge::StaticPlaces;
use crate::lodge::{Lent, NoPlace, Strong};
use wz_platform::os::{Condvar, Mutex, MutexGuard};
use wz_platform::sync::Lock;
#[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
use wz_session_core::bounded::Profile;
#[cfg(any(
    all(test, feature = "std"),
    all(not(feature = "std"), not(feature = "os-sys"))
))]
use wz_session_core::bounded::{Heap, Static};
use wz_session_core::caps;

/// The token's state, under one lock so "cancel has started", "the fans are off the list" and
/// "no registration can land" are one fact rather than three.
struct Inner {
    /// The first registered fan not yet cancelled; each links the next.
    head: Option<NonNull<CancellableFan>>,
    /// A cancel has started: no fan registers from now on.
    started: bool,
    /// Fans registered and not yet dropped, plus one while a cancel is RUNNING its fans'
    /// cancels (upstream's `execution_finished_notifier`), so a concurrent cancel cannot return
    /// before those have finished.
    active: usize,
    /// The fans have been cancelled.
    cancelled: bool,
}

// SAFETY: the fans `head` reaches are `Sync`, and the list is read and changed only under the
// token's lock.
unsafe impl Send for Inner {}

/// A cancellation token shared by every handle a C program holds on it, or lying in the place of
/// what owns it (a querier's).
pub struct CancellationToken {
    inner: Mutex<Inner>,
    idle: Condvar,
}

impl CancellationToken {
    /// A fresh, uncancelled token, made in `place`, where it stays: its lock and its condition
    /// variable are made there ([`wz_platform::os::mutex_in`]).
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The token is not moved from `place` until it is dropped there.
    pub unsafe fn init_in(place: NonNull<Self>) {
        let at = place.as_ptr();
        // SAFETY: each field is a place inside `place`, so not null, and the caller's contract is
        // `mutex_in`'s and `condvar_in`'s for it; each is made once.
        unsafe {
            wz_platform::os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).inner)), |inner| {
                inner.write(Inner {
                    head: None,
                    started: false,
                    active: 0,
                    cancelled: false,
                })
            });
            wz_platform::os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).idle)));
        }
    }

    /// A fresh, uncancelled token, shared by counts: in a place of the process's table of tokens
    /// in a kernel's build, which asks nothing of a heap, and in a box of its own on a host;
    /// [`NoPlace`] when every place is held or the heap refuses the box.
    pub fn new() -> Result<Strong<Self>, NoPlace> {
        let make = |place: NonNull<Self>| {
            // SAFETY: the place is its lodging's, valid for one token, holding none, never moved.
            unsafe { Self::init_in(place) }
        };
        // SAFETY: `make` makes the whole token in the place it is handed.
        unsafe { lodge_token(make) }
    }

    /// Lock. The port's lock treats a poisoned one as usable: every critical
    /// section here leaves `Inner` consistent before it can panic.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock()
    }

    /// Whether the fans have been cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// Cancel: cancel every registered fan, then wait until every registered fan has been
    /// dropped.
    pub fn cancel(&self) {
        self.cancel_without_waiting();
        let mut inner = self.lock();
        while inner.active > 0 {
            inner = self.idle.wait(inner);
        }
    }

    /// Cancel every registered fan, as [`Self::cancel`] does, and return without waiting for them
    /// to be dropped: for a caller inside a call that a registered fan's drop follows (its get's
    /// own callback, below on this stack) or under a lock the gets' calls take, whose wait would
    /// be for itself. Each fan is dropped as its get's calls end, and what the get reaches stands
    /// until then by a count of its own. A cancel started before this one runs its fans' cancels
    /// on its own thread, and this one returns at once.
    // One body for both forms.
    #[inline(never)]
    pub fn cancel_without_waiting(&self) {
        let runs = {
            let mut inner = self.lock();
            let runs = !inner.started;
            if runs {
                inner.started = true;
                // This call cancels the fans; hold the group open meanwhile.
                inner.active = inner.active.saturating_add(1);
            }
            runs
        };
        if runs {
            // One fan at a time, taken off the list under the lock and cancelled after it: once
            // off the list the fan is not touched again here, since its cancel may end its get
            // and give back the place it lies in.
            while let Some(taken) = self.take_first() {
                taken.run();
            }
            let mut inner = self.lock();
            inner.cancelled = true;
            // The count this call took above.
            inner.active = inner.active.saturating_sub(1);
            if inner.active == 0 {
                self.idle.notify_all();
            }
        }
    }

    /// Take the first registered fan off the list and mark it cancelled, answering what cancels
    /// its legs; `None` once the list is empty.
    fn take_first(&self) -> Option<Cancelling> {
        let mut inner = self.lock();
        let node = inner.head?;
        // SAFETY: a linked fan stands until its drop unlinks it, which takes this lock.
        let fan = unsafe { node.as_ref() };
        // SAFETY: a fan's link is read and written only under its token's lock, held here.
        let link = unsafe { &mut *fan.link.get() };
        inner.head = link.next.take();
        link.linked = false;
        Some(fan.mark_cancelled().unwrap_or_default())
    }

    /// Fans registered and not yet dropped, plus a running cancel. For tests and diagnostics.
    pub fn active(&self) -> usize {
        self.lock().active
    }
}

/// The token a fan is registered on: one its handles share, or one lying in its owner's place.
pub struct TokenRef(Held);

enum Held {
    Shared(Strong<CancellationToken>),
    Placed(NonNull<CancellationToken>),
}

impl TokenRef {
    /// A token the program's handles share; the fan holds one more of them.
    pub fn shared(token: Strong<CancellationToken>) -> Self {
        Self(Held::Shared(token))
    }

    /// A token lying in its owner's place, as a querier's does.
    ///
    /// # Safety
    /// `token` does not move, and is not dropped until every fan registered on it has been
    /// dropped: its owner cancels it, which waits for them, before letting it go.
    pub unsafe fn placed(token: &CancellationToken) -> Self {
        Self(Held::Placed(NonNull::from(token)))
    }

    fn get(&self) -> &CancellationToken {
        match &self.0 {
            Held::Shared(token) => token,
            // SAFETY: `placed`'s caller keeps the token standing while a fan holds it.
            Held::Placed(token) => unsafe { token.as_ref() },
        }
    }
}

/// What the engine attached to a fan knows the fan's get by, named by that engine as it attaches
/// ([`CancellableFan::attach`]) and handed back to it when the fan is cancelled or over: the get's
/// row where the engine keeps one ([`Self::of_row`]), whose generation tells a later get in the
/// same row apart, or a serial of its own ([`Self::serial`]). A fan's place is given back with its
/// get and may hold the next get's fan, so a cancel still running for the first must not name the
/// second: either form tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FanKey(u64);

/// The serials [`FanKey::serial`] hands out, one each.
static SERIALS: Lock<u64> = Lock::new(0);

impl FanKey {
    /// The key of the get the engine keeps as the row `word` names, a handle of its tables as one
    /// word.
    pub const fn of_row(word: u64) -> Self {
        Self(word)
    }

    /// The row word a key of [`Self::of_row`] holds.
    pub const fn row(self) -> u64 {
        self.0
    }

    /// A key no other serial is, for an engine that keeps no row of the fan's get to name it by.
    pub fn serial() -> Self {
        Self(SERIALS.with(|next| {
            *next = next.wrapping_add(1).max(1);
            *next
        }))
    }
}

/// The engine end of a fan's cancellation: the engine that issued the get ends it.
pub trait FanCanceller: Send + Sync {
    /// End the get the engine named `key` as it attached the fan, every leg of it still pending.
    /// Called with no lock of the fan's or its token's held, and possibly more than once for one
    /// fan.
    fn cancel_fan(&self, key: FanKey);

    /// The fan `key` is dropped without having been cancelled: forget whatever is kept for it.
    /// An engine whose pending legs end before their fan does keeps nothing past them, which is
    /// the provided answer.
    fn fan_over(&self, key: FanKey) {
        let _ = key;
    }
}

/// What names a session's engine in the table of engines its own crate keeps, which keeps nothing
/// of the engine standing: a row and the generation the row was at when the engine was put in it.
/// The port only hands it back to that crate ([`Canceller::Engine`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineAt {
    /// The row of the table.
    pub row: usize,
    /// The generation of the row the engine was put in at.
    pub generation: u32,
}

/// What a fan tells the engine that ends its legs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanEnd {
    /// The fan was cancelled: end its legs ([`FanCanceller::cancel_fan`]).
    Cancel(FanKey),
    /// The fan was dropped uncancelled ([`FanCanceller::fan_over`]).
    Over(FanKey),
}

impl FanEnd {
    /// Tell `canceller` this end.
    pub fn tell<C: FanCanceller + ?Sized>(self, canceller: &C) {
        match self {
            Self::Cancel(key) => canceller.cancel_fan(key),
            Self::Over(key) => canceller.fan_over(key),
        }
    }
}

/// The engine end a fan is attached to: one that stands for the whole process, or a session's
/// engine named in its crate's table ([`EngineAt`]), which keeps nothing of the engine standing
/// and reaches nothing once its session closed.
#[derive(Clone, Copy)]
pub enum Canceller {
    /// A canceller of the process's, which every engine of a kind shares.
    Static(&'static dyn FanCanceller),
    /// The engine `at` names, told a fan's end by `ends`, its crate's: under a count of the
    /// engine taken for the call while its session is open, and not at all once it closed.
    Engine {
        /// The engine, in its crate's table.
        at: EngineAt,
        /// What reaches the engine `at` names and tells it the end.
        ends: fn(EngineAt, FanEnd),
    },
}

impl Canceller {
    /// Tell the canceller `end`: at once for a static one, through its crate for an engine's.
    fn tell(self, end: FanEnd) {
        match self {
            Self::Static(canceller) => end.tell(canceller),
            Self::Engine { at, ends } => ends(at, end),
        }
    }
}

/// What cancels a fan's get, taken from it as it is cancelled: nothing for a fan no engine
/// attached yet.
#[derive(Default)]
struct Cancelling {
    attached: Option<(Canceller, FanKey)>,
}

impl Cancelling {
    fn run(self) {
        if let Some((canceller, key)) = self.attached {
            canceller.tell(FanEnd::Cancel(key));
        }
    }
}

/// The fan's own state, under its lock.
struct FanState {
    /// Cancelled: by its token, or by its owner. Nothing further is issued.
    cancelled: bool,
    /// The engine that ends the fan's get, and the key it named the get by, both written by its
    /// attachment.
    attached: Option<(Canceller, FanKey)>,
}

/// A fan's place in its token's list, read and written under the token's lock.
struct Link {
    next: Option<NonNull<CancellableFan>>,
    linked: bool,
}

/// One get, issued across a fan of faces, as one thing to cancel, and the get's registration on
/// its token.
///
/// The engine names the get by the key it attaches the fan with (its row, where it keeps one) and
/// ends it, every leg with it, through the one canceller it attaches. The fan is registered BEFORE
/// the first face is issued (upstream's ordering), so a token cancelled mid-fan must be able to
/// stop the loop: a cancelled fan refuses the engine's attachment, and the engine issues nothing
/// further.
pub struct CancellableFan {
    state: Lock<FanState>,
    /// The token this fan is registered on; written once by its owner before the fan is handed
    /// to an engine, and read in its drop.
    token: UnsafeCell<Option<TokenRef>>,
    link: UnsafeCell<Link>,
}

// SAFETY: `state` is behind its lock; `link` is read and written only under the token's lock;
// `token` is written by `register`, whose caller has the fan to itself, and read by the drop.
unsafe impl Send for CancellableFan {}
// SAFETY: as `Send`'s.
unsafe impl Sync for CancellableFan {}

impl Default for CancellableFan {
    fn default() -> Self {
        Self::new()
    }
}

impl CancellableFan {
    /// An empty, uncancelled fan, registered on no token.
    pub const fn new() -> Self {
        Self {
            state: Lock::new(FanState {
                cancelled: false,
                attached: None,
            }),
            token: UnsafeCell::new(None),
            link: UnsafeCell::new(Link {
                next: None,
                linked: false,
            }),
        }
    }

    /// Register the fan on `token`, before any leg is issued. `false` when the token has
    /// already started cancelling: the caller then fails the get without issuing it.
    ///
    /// # Safety
    /// Called once, by the fan's owner before it hands the fan to an engine; the fan does not
    /// move from here until it is dropped or taken off its token's list ([`Self::leave_token`]).
    pub unsafe fn register(&self, token: TokenRef) -> bool {
        let slot = self.token.get();
        // SAFETY: the caller's: nothing else reaches the token slot yet.
        let token = unsafe { (*slot).insert(token) }.get();
        let linked = {
            let mut inner = token.lock();
            if inner.started {
                false
            } else {
                // SAFETY: the link is written under the token's lock, held here.
                unsafe {
                    *self.link.get() = Link {
                        next: inner.head,
                        linked: true,
                    };
                }
                inner.head = Some(NonNull::from(self));
                inner.active = inner.active.saturating_add(1);
                true
            }
        };
        if !linked {
            // Let go of the token after its lock: this may be its last handle.
            // SAFETY: as above.
            drop(unsafe { (*slot).take() });
        }
        linked
    }

    /// Take the fan off its token's list where it lies, the token's count of it kept until its
    /// drop: what the holder of a fan registered where it lay does before it moves the fan, as a
    /// table moves a row it retired out of its slot to let it go. The token reaches a listed fan
    /// by where it lies, so a later cancel reaches nothing of the moved one, and still waits for
    /// its drop. A fan not listed (registered on no token, cancelled, or taken off already) is
    /// left as it is. Called where nothing writes the fan's token, which is written only by
    /// [`Self::register`], before the fan is handed on, and by its drop.
    pub fn leave_token(&self) {
        // SAFETY: as said above, nothing writes the token slot while the fan is shared.
        let Some(token) = (unsafe { &*self.token.get() }).as_ref() else {
            return;
        };
        self.unlink(&mut token.get().lock().head);
    }

    /// Take the fan off the list `head` begins, its token's, read under that token's lock, which
    /// the caller holds; nothing when it is not listed.
    fn unlink(&self, head: &mut Option<NonNull<Self>>) {
        let me: *const Self = self;
        let link = self.link.get();
        // SAFETY: the links are read and written under the token's lock, which the caller holds,
        // and a linked fan stands where it lies until it is taken off the list.
        unsafe {
            if (*link).linked {
                let mut at: *mut Option<NonNull<Self>> = head;
                while let Some(node) = *at {
                    if core::ptr::eq(node.as_ptr(), me) {
                        *at = (*link).next.take();
                        break;
                    }
                    at = &mut (*node.as_ref().link.get()).next;
                }
                (*link).linked = false;
            }
        }
    }

    /// Attach the engine that ends this fan's get, which it knows the get by `key`. `false` when
    /// the fan has already been cancelled: the engine then ends what it issued itself and issues
    /// nothing further. A fan's get is issued by one engine, so a second attachment keeps the
    /// first.
    pub fn attach(&self, canceller: Canceller, key: FanKey) -> bool {
        self.state.with(|state| {
            if state.cancelled {
                return false;
            }
            if state.attached.is_none() {
                state.attached = Some((canceller, key));
            }
            true
        })
    }

    /// The key the engine attached this fan with, while it stands attached and uncancelled: what
    /// an engine that names its fans itself reads to tag a later leg of the same get.
    pub fn attached_key(&self) -> Option<FanKey> {
        self.state.with(|state| state.attached.map(|(_, key)| key))
    }

    /// Whether the fan has been cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.state.with(|state| state.cancelled)
    }

    /// Cancel the fan: every leg issued so far is ended, and none further is issued.
    pub fn cancel(&self) {
        if let Some(cancelling) = self.mark_cancelled() {
            cancelling.run();
        }
    }

    /// Mark the fan cancelled and take what ends its legs, to run with no lock held; `None`
    /// when it was cancelled already.
    fn mark_cancelled(&self) -> Option<Cancelling> {
        self.state.with(|state| {
            if state.cancelled {
                return None;
            }
            state.cancelled = true;
            Some(Cancelling {
                attached: state.attached.take(),
            })
        })
    }
}

impl Drop for CancellableFan {
    fn drop(&mut self) {
        // Not cancelled: its engine is told it is over.
        if let Some((canceller, key)) = self.state.with(|state| state.attached.take()) {
            canceller.tell(FanEnd::Over(key));
        }
        let Some(token) = self.token.get_mut().take() else {
            return;
        };
        {
            let mut inner = token.get().lock();
            self.unlink(&mut inner.head);
            // The count `register` took for this fan.
            inner.active = inner.active.saturating_sub(1);
            if inner.active == 0 {
                token.get().idle.notify_all();
            }
        }
        // Let go of the token after its lock: this may be its last handle.
        drop(token);
    }
}

/// A fan in a box of its own registered on `token`, counted for a caller that shares the fan
/// among the legs it issues. `Ok(None)` when the token has already started cancelling: the caller
/// then fails the get without issuing it. [`NoPlace`] when the heap has no room for the fan.
pub fn register_fan(
    token: &Strong<CancellationToken>,
) -> Result<Option<Strong<CancellableFan>>, NoPlace> {
    let fan = Strong::new_at(Lent::try_boxed()?, CancellableFan::new());
    // SAFETY: the fan lies in its box, which does not move until its last count drops it, and no
    // engine has it yet.
    Ok(unsafe { fan.register(TokenRef::shared(token.clone())) }.then_some(fan))
}

/// The fan of a get whose callback names its token ([`crate::ReplyCallback::cancelled_by`]), in a
/// box of its own and registered on that token, for an engine that keeps the get's legs on the
/// heap and no row of the get to keep the fan in: `Ok(None)` for a callback of no token,
/// [`crate::Refusal::Cancelled`] when the token started cancelling already, and
/// [`crate::Refusal::NoRoom`] when the heap has no room for the fan. The caller holds the fan
/// until after the get's callback is let go of, so a cancel waiting on it returns after the
/// callback's drop.
pub fn fan_of_callback(
    callback: &mut crate::ReplyCallback,
) -> Result<Option<Strong<CancellableFan>>, crate::Refusal> {
    let Some(token) = callback.take_token() else {
        return Ok(None);
    };
    let fan = Strong::new_at(
        Lent::try_boxed().map_err(|NoPlace| crate::Refusal::NoRoom)?,
        CancellableFan::new(),
    );
    // SAFETY: the fan lies in its box, which does not move until its last count drops it, and no
    // engine has it yet.
    if unsafe { fan.register(token) } {
        Ok(Some(fan))
    } else {
        Err(crate::Refusal::Cancelled)
    }
}

/// How many tokens a kernel's build on the fixed storage policy holds at once, read off the
/// build's limits: a token is held to cancel gets, and a process has at most this many gets
/// pending at once, each of its engines' rows ([`caps::ENGINE_ROWS`]) as many as its session's
/// tables admit, queries and a querier's queries in one ([`caps::MAX_PENDING_QUERIES`]) and
/// liveliness gets in the other ([`caps::MAX_PENDING_LIVELINESS_GETS`]). A program holding a token
/// for each get it has pending is never refused one; the next past them is, as a full heap refuses
/// pico's. Moved as those limits are, by the build's configuration.
pub const TOKEN_PLACES: usize = caps::ENGINE_ROWS
    .saturating_mul(caps::MAX_PENDING_QUERIES.saturating_add(caps::MAX_PENDING_LIVELINESS_GETS));

/// The token `make` writes, where the build's storage policy places a kernel's tokens
/// ([`TokenSource`]), or [`NoPlace`] when there is no room for it.
///
/// # Safety
/// `make` leaves a whole token in the place it is handed, which is valid for writes of one.
#[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
unsafe fn lodge_token(
    make: impl FnOnce(NonNull<CancellationToken>),
) -> Result<Strong<CancellationToken>, NoPlace> {
    // SAFETY: the caller's.
    unsafe { <Profile as TokenSource>::lodge(make) }
}

/// Where a kernel's build places its tokens, by a storage policy of the session core
/// (`wz_session_core::bounded`): the build's policy (`Profile`) decides for every token, as it
/// decides where the cooperative engine's rows come from; a host's build boxes each token on
/// either policy.
#[cfg(any(
    all(test, feature = "std"),
    all(not(feature = "std"), not(feature = "os-sys"))
))]
trait TokenSource {
    /// The token `make` writes in a place of the policy, or [`NoPlace`] when it has no room.
    ///
    /// # Safety
    /// As [`lodge_token`].
    unsafe fn lodge<F: FnOnce(NonNull<CancellationToken>)>(
        make: F,
    ) -> Result<Strong<CancellationToken>, NoPlace>;
}

/// The heap policy: each token in a box of its own, as a host's is, so a process holds as many as
/// its heap has room for, as zenoh-pico allocates each.
#[cfg(any(
    all(test, feature = "std"),
    all(not(feature = "std"), not(feature = "os-sys"))
))]
impl TokenSource for Heap {
    unsafe fn lodge<F: FnOnce(NonNull<CancellationToken>)>(
        make: F,
    ) -> Result<Strong<CancellationToken>, NoPlace> {
        // SAFETY: the caller's.
        unsafe { Strong::try_boxed_in(make) }
    }
}

/// The fixed policy: [`TOKEN_PLACES`] places of the process's in static memory, the next token
/// past them refused, and nothing of the heap.
#[cfg(any(
    all(test, feature = "std"),
    all(not(feature = "std"), not(feature = "os-sys"))
))]
impl TokenSource for Static {
    unsafe fn lodge<F: FnOnce(NonNull<CancellationToken>)>(
        make: F,
    ) -> Result<Strong<CancellationToken>, NoPlace> {
        static TOKENS: StaticPlaces<CancellationToken, TOKEN_PLACES> = StaticPlaces::new();
        // SAFETY: the caller's.
        unsafe { lodge_in_table(&TOKENS, make) }
    }
}

/// The token `make` writes, in a place of `table`, or [`NoPlace`] when every one is held.
///
/// # Safety
/// As [`lodge_token`].
#[cfg(any(
    all(test, feature = "std"),
    all(not(feature = "std"), not(feature = "os-sys"))
))]
unsafe fn lodge_in_table<const N: usize>(
    table: &'static StaticPlaces<CancellationToken, N>,
    make: impl FnOnce(NonNull<CancellationToken>),
) -> Result<Strong<CancellationToken>, NoPlace> {
    let lent = table.lend().ok_or(NoPlace)?;
    // SAFETY: the caller's.
    Ok(unsafe { Strong::lodge_at(lent, make) })
}

/// The token `make` writes, in a box of its own, or [`NoPlace`] when the heap refuses it.
///
/// # Safety
/// As the kernel's form.
#[cfg(any(feature = "std", feature = "os-sys"))]
unsafe fn lodge_token(
    make: impl FnOnce(NonNull<CancellationToken>),
) -> Result<Strong<CancellationToken>, NoPlace> {
    // SAFETY: the caller's.
    unsafe { Strong::try_boxed_in(make) }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    // The tests' own shared state is std's; the token's lock is the port's.
    use std::sync::Mutex;
    use std::time::Duration;

    /// An engine that writes down what it was asked to do, by fan.
    #[derive(Default)]
    struct Seen(Mutex<Vec<(FanKey, &'static str)>>);

    impl FanCanceller for Seen {
        fn cancel_fan(&self, key: FanKey) {
            self.0.lock().unwrap().push((key, "cancel"));
        }
        fn fan_over(&self, key: FanKey) {
            self.0.lock().unwrap().push((key, "over"));
        }
    }

    impl Seen {
        fn taken(&self) -> Vec<(FanKey, &'static str)> {
            self.0.lock().unwrap().clone()
        }
    }

    /// A stand-in engine for the whole test process, as a static canceller is: each test's own.
    fn engine() -> &'static Seen {
        Box::leak(Box::default())
    }

    fn canceller_of(engine: &'static Seen) -> Canceller {
        Canceller::Static(engine)
    }

    /// A registered fan is cancelled through the engine attached to it, by its key, and the
    /// token's `cancel` does not return until the fan is dropped; a cancelled token refuses the
    /// next registration. Turned red by a cancel that returns before the fan's drop, or that
    /// does not reach the fan's engine.
    #[test]
    fn a_registered_fan_is_cancelled_through_its_engine_and_waited_for() {
        let token = CancellationToken::new().expect("a token place is free");
        let engine = engine();
        let fan = register_fan(&token)
            .expect("the test's heap")
            .expect("a fresh token registers");
        let key = FanKey::serial();
        assert!(fan.attach(canceller_of(engine), key));
        assert_eq!(token.active(), 1);
        let order = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            s.spawn(|| {
                token.cancel();
                order.lock().unwrap().push("cancel returned");
            });
            while engine.taken().is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(50));
            order.lock().unwrap().push("fan dropped");
            drop(fan);
        });
        assert_eq!(
            *order.lock().unwrap(),
            vec!["fan dropped", "cancel returned"]
        );
        assert_eq!(engine.taken(), vec![(key, "cancel")]);
        assert!(token.is_cancelled());
        assert_eq!(token.active(), 0);
        assert!(
            register_fan(&token).expect("the test's heap").is_none(),
            "cancel has started"
        );
    }

    /// A fan taken off its token's list where it lies is reached by no later cancel of the token,
    /// so it may move, and the token still counts it until its drop; a fan of the same token left
    /// on the list is cancelled. The CONTROL is that fan. Turned red by a `leave_token` that
    /// leaves the fan listed (the cancel marks it), or that gives back its count (the token falls
    /// idle before the moved fan's drop).
    #[test]
    fn a_fan_taken_off_its_token_is_not_reached_and_is_still_counted() {
        let token = CancellationToken::new().expect("a token place is free");
        let left = Box::new(CancellableFan::new());
        let listed = Box::new(CancellableFan::new());
        // SAFETY: each fan lies in its box and moves only once taken off the list.
        unsafe {
            assert!(left.register(TokenRef::shared(token.clone())));
            assert!(listed.register(TokenRef::shared(token.clone())));
        }
        assert_eq!(token.active(), 2);
        left.leave_token();
        left.leave_token();
        let moved: CancellableFan = *left;
        token.cancel_without_waiting();
        assert!(
            !moved.is_cancelled(),
            "the cancel reached no fan off its list"
        );
        assert!(
            listed.is_cancelled(),
            "CONTROL: the listed fan is cancelled"
        );
        assert_eq!(token.active(), 2, "both are counted until their drop");
        drop(listed);
        assert_eq!(token.active(), 1);
        drop(moved);
        assert_eq!(
            token.active(),
            0,
            "the moved fan's drop gives its count back"
        );
    }

    /// A get whose callback names no token is handed no fan; one whose callback names a token
    /// gets a fan registered on it, counted by the token until the fan's drop; one whose token
    /// was cancelled already is refused as cancelled, and its token is taken either way. Turned
    /// red by a fan made for a callback of no token, a fan left unregistered, or a cancelled token
    /// read as want of room.
    #[test]
    fn a_callbacks_token_gives_its_get_a_registered_fan_or_refuses_it_cancelled() {
        use wz_session_core::reply_sink::ReplyView;
        unsafe fn nothing(
            _call: crate::CCall,
            _context: *mut core::ffi::c_void,
            _: &dyn ReplyView,
        ) {
        }
        // SAFETY: the closure has no context, no function and no drop.
        let plain =
            || unsafe { crate::ReplyCallback::c(nothing, None, core::ptr::null_mut(), None, None) };
        let mut untokened = plain();
        assert!(matches!(fan_of_callback(&mut untokened), Ok(None)));

        let token = CancellationToken::new().expect("a token place is free");
        let Ok(mut named) = plain().cancelled_by(TokenRef::shared(token.clone())) else {
            panic!("a C program's closure carries its token");
        };
        let fan = fan_of_callback(&mut named)
            .expect("a fresh token registers")
            .expect("a token's get has a fan");
        assert_eq!(token.active(), 1, "the fan is registered");
        assert!(named.take_token().is_none(), "the token was taken");
        drop(fan);
        assert_eq!(token.active(), 0);

        token.cancel();
        let Ok(mut late) = plain().cancelled_by(TokenRef::shared(token.clone())) else {
            panic!("a C program's closure carries its token");
        };
        assert!(matches!(
            fan_of_callback(&mut late),
            Err(crate::Refusal::Cancelled)
        ));
        assert!(late.take_token().is_none(), "the token was taken");

        let shared = crate::ReplyCallback::shared(|_: &dyn ReplyView| {});
        assert!(
            shared
                .cancelled_by(TokenRef::shared(token.clone()))
                .is_err(),
            "a Rust program's closure carries no token and hands it back"
        );
    }

    /// A cancel that does not wait cancels every registered fan through its engine and returns
    /// with a fan still standing; the fan's drop later closes the token's group as it would have
    /// under a waiting cancel. Turned red by a cancel without waiting that waits for the fans
    /// (the cancel returns only after the fan's drop here) or that leaves a fan uncancelled.
    #[test]
    fn a_cancel_without_waiting_returns_before_its_fans_are_dropped() {
        let token = CancellationToken::new().expect("a token place is free");
        let engine = engine();
        let fan = register_fan(&token)
            .expect("the test's heap")
            .expect("a fresh token registers");
        let key = FanKey::serial();
        assert!(fan.attach(canceller_of(engine), key));
        let (done, returned) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                token.cancel_without_waiting();
                let _ = done.send(());
            });
            let returned_first = returned.recv_timeout(Duration::from_secs(10)).is_ok();
            // Dropped either way, so a cancel that waits is let go of and the scope ends.
            drop(fan);
            assert!(returned_first, "the cancel returned with the fan standing");
        });
        assert_eq!(engine.taken(), vec![(key, "cancel")]);
        assert!(token.is_cancelled());
        assert_eq!(token.active(), 0, "the fan's drop closed the group");
        assert!(
            register_fan(&token).expect("the test's heap").is_none(),
            "cancel has started"
        );
    }

    /// A fan cancelled before its engine attached refuses the attachment, and a fan dropped
    /// uncancelled tells its engine it is over. Turned red by an attachment a cancelled fan
    /// accepts, which would issue legs nothing cancels.
    #[test]
    fn a_cancelled_fan_refuses_its_engine_and_an_uncancelled_one_says_it_is_over() {
        let engine = engine();
        let canceller = canceller_of(engine);
        let fan = CancellableFan::new();
        fan.cancel();
        assert!(fan.is_cancelled());
        assert!(!fan.attach(canceller, FanKey::serial()));
        drop(fan);
        assert!(engine.taken().is_empty(), "no engine was attached");

        let fan = CancellableFan::new();
        let key = FanKey::serial();
        assert!(fan.attach(canceller, key));
        drop(fan);
        assert_eq!(engine.taken(), vec![(key, "over")]);
    }

    /// Fans lying in places of their own, on a token lying in its owner's: one dropped from the
    /// middle of the list is unlinked, and the cancel reaches exactly the others. Turned red by
    /// an unlink that leaves the dropped fan on the list.
    #[test]
    fn a_fan_dropped_from_the_middle_is_off_its_tokens_list() {
        let token = CancellationToken::new().expect("a token place is free");
        let engine = engine();
        let canceller = canceller_of(engine);
        let mut fans: Vec<Box<CancellableFan>> = (0..3).map(|_| Box::default()).collect();
        let keys: Vec<FanKey> = fans.iter().map(|_| FanKey::serial()).collect();
        for (fan, key) in fans.iter().zip(&keys) {
            // SAFETY: each fan is its box's and is not moved; the token is dropped after them.
            assert!(unsafe { fan.register(TokenRef::placed(&token)) });
            assert!(fan.attach(canceller, *key));
        }
        assert_eq!(token.active(), 3);
        drop(fans.remove(1));
        assert_eq!(token.active(), 2);
        assert_eq!(engine.taken(), vec![(keys[1], "over")]);
        std::thread::scope(|s| {
            s.spawn(|| token.cancel());
            while engine.taken().len() < 3 {
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(fans);
        });
        assert_eq!(
            engine.taken(),
            vec![(keys[1], "over"), (keys[2], "cancel"), (keys[0], "cancel")]
        );
        assert_eq!(token.active(), 0);
    }

    /// A fan cancelled twice, by its owner and by its token, asks its engine to end its legs once,
    /// by its key. Turned red by a second cancel that reaches the engine again.
    #[test]
    fn a_fan_cancelled_twice_asks_its_engine_once() {
        let engine = engine();
        let fan = CancellableFan::new();
        let key = FanKey::serial();
        assert!(fan.attach(canceller_of(engine), key));
        fan.cancel();
        fan.cancel();
        assert_eq!(engine.taken(), vec![(key, "cancel")]);
        drop(fan);
        assert_eq!(
            engine.taken(),
            vec![(key, "cancel")],
            "a cancelled fan is not over again at its drop"
        );
    }

    /// A fan is known by the key its engine attached it with, and by nothing of its own: a cancel
    /// hands the engine the row it named, and a fan cancelled before any engine attached tells
    /// nobody. The CONTROL is the row word read back off the key. Turned red by a fan that names
    /// itself (its address or a serial of its own) in place of the engine's key.
    #[test]
    fn a_fan_hands_its_engine_back_the_row_it_was_attached_with() {
        let key = FanKey::of_row(0x0002_0005);
        assert_eq!(key.row(), 0x0002_0005, "CONTROL: the key holds its row");
        let engine = engine();
        let fan = CancellableFan::new();
        assert!(fan.attach(canceller_of(engine), key));
        assert!(
            fan.attach(canceller_of(engine), FanKey::of_row(9)),
            "a second attachment keeps the first"
        );
        fan.cancel();
        assert_eq!(engine.taken(), vec![(key, "cancel")]);

        let unattached = CancellableFan::new();
        unattached.cancel();
        drop(unattached);
        assert_eq!(engine.taken(), vec![(key, "cancel")], "no engine was told");
    }
    /// What the engine-end canceller was told, with the engine it named.
    static TOLD: Mutex<Vec<(EngineAt, FanEnd)>> = Mutex::new(Vec::new());

    fn told(at: EngineAt, end: FanEnd) {
        TOLD.lock().unwrap().push((at, end));
    }

    /// A fan attached to an engine named in its crate's table hands that crate the name and the
    /// end: a cancel as a cancel of the fan's key, a drop uncancelled as the fan being over.
    /// Turned red by an engine end told of the wrong engine, or the two ends swapped.
    #[test]
    fn an_engine_named_in_its_crates_table_is_told_the_fans_end_through_its_crate() {
        let at = EngineAt {
            row: 3,
            generation: 8,
        };
        let cancelled = CancellableFan::new();
        let key = FanKey::of_row(0x0003_0007);
        assert!(cancelled.attach(Canceller::Engine { at, ends: told }, key));
        cancelled.cancel();
        let dropped = CancellableFan::new();
        let over = FanKey::serial();
        assert!(dropped.attach(Canceller::Engine { at, ends: told }, over));
        drop(dropped);
        assert_eq!(
            *TOLD.lock().unwrap(),
            vec![(at, FanEnd::Cancel(key)), (at, FanEnd::Over(over))]
        );
    }

    /// The kernel's table of tokens holds as many tokens as the build's limits let a process have
    /// gets pending, refuses the next, and takes a token's place back with its last count.
    ///
    /// # Control
    ///
    /// Every place up to the bound is the control. A table sized apart from the limits, or one
    /// that lends a held place, reds the count or the refusal.
    #[test]
    fn the_table_of_tokens_holds_one_per_pending_get_and_refuses_the_next() {
        static TABLE: StaticPlaces<CancellationToken, TOKEN_PLACES> = StaticPlaces::new();
        assert_eq!(
            TOKEN_PLACES,
            caps::ENGINE_ROWS * (caps::MAX_PENDING_QUERIES + caps::MAX_PENDING_LIVELINESS_GETS),
            "the bound is the gets a process can have pending"
        );
        let make = |place: NonNull<CancellationToken>| {
            // SAFETY: the place is its lodging's, valid for one token, holding none, never moved.
            unsafe { CancellationToken::init_in(place) }
        };
        let mut held = Vec::new();
        for _ in 0..TOKEN_PLACES {
            // SAFETY: `make` makes the whole token.
            let token = unsafe { lodge_in_table(&TABLE, make) };
            held.push(token.expect("CONTROL: a place up to the bound"));
        }
        // SAFETY: as above.
        let past = unsafe { lodge_in_table(&TABLE, make) };
        assert_eq!(past.err(), Some(NoPlace), "one past the bound is refused");
        drop(held.pop());
        // SAFETY: as above.
        let again = unsafe { lodge_in_table(&TABLE, make) };
        assert!(
            again.is_ok(),
            "a token's place goes back with its last count"
        );
    }

    /// A kernel's token lies where the storage policy places it: on the heap policy in a box of its
    /// own, so a process holds more than the fixed policy's places, and on the fixed policy in the
    /// static places, which refuse the one past them.
    ///
    /// # Control
    ///
    /// The fixed policy's places up to the bound are the control. Turned red by a policy that
    /// lodges in the other's source: the heap's tokens bounded by the places, or the fixed
    /// policy's boxed past them.
    #[test]
    fn a_kernels_token_lies_where_the_storage_policy_places_it() {
        let make = |place: NonNull<CancellationToken>| {
            // SAFETY: the place is its lodging's, valid for one token, holding none, never moved.
            unsafe { CancellationToken::init_in(place) }
        };
        let boxed: Vec<Strong<CancellationToken>> = (0..=TOKEN_PLACES)
            .map(|_| {
                // SAFETY: `make` makes the whole token.
                unsafe { <Heap as TokenSource>::lodge(make) }.expect("the heap has room")
            })
            .collect();
        assert_eq!(boxed.len(), TOKEN_PLACES + 1, "no place bounds the heap's");
        let placed: Vec<Strong<CancellationToken>> = (0..TOKEN_PLACES)
            .map(|_| {
                // SAFETY: as above.
                unsafe { <Static as TokenSource>::lodge(make) }.expect("CONTROL: a place")
            })
            .collect();
        // SAFETY: as above.
        let past = unsafe { <Static as TokenSource>::lodge(make) };
        assert_eq!(past.err(), Some(NoPlace), "one past the places is refused");
        drop(placed);
        drop(boxed);
    }
}
