// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ONE cancellation token both C ABIs hand out, and the link a get registers on it.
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
//! a get names itself to the link it registers, whichever engine that is.
//!
//! ## The contract
//!
//! * A get's registration IS its [`TokenLink`]: [`TokenLink::register`] links it into its
//!   token's list, so registering takes no memory, and the link lies wherever the get keeps it
//!   (the get's row in the session's tables, or a place of the caller's). Registering is refused
//!   once a cancel has STARTED, so a query issued with an already-cancelled token fails instead of
//!   running uncancellably (upstream's "Query was cancelled" / `Z_ERR_CANCELLED`).
//! * A link names what ends its get from the moment it registers: ONE engine canceller
//!   ([`FanCanceller`]) and the key that engine knows the get by ([`FanKey`]), the get's own row
//!   where the engine keeps one. The cancel is the engine's end of that get, whenever it comes,
//!   and whether the get was already ended is the engine's to know (a row's generation, a table
//!   of the engine's): the link keeps no state of the get of its own, and no leg carries an undo.
//! * The link is dropped when the get is over by any route (completed, timed out, its face lost,
//!   cancelled), after its callbacks: its drop unlinks it and leaves the token's sync group.
//! * [`CancellationToken::cancel`] takes each link off the list under the token's lock and tells
//!   its engine with no lock held (the engine's cancel drops a pending leg, whose callback's drop
//!   runs the C `drop(context)`, and a C callback may re-enter the session), then blocks until
//!   every registered link has been dropped. A concurrent second `cancel` waits for the first's
//!   cancels as well as the links.
//! * [`CancellationToken::is_cancelled`] is true once the links have been cancelled, which is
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
//! an MCU kernel's in an image. A link takes no lock of its own.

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
    /// The first registered link not yet cancelled; each links the next.
    head: Option<NonNull<TokenLink>>,
    /// A cancel has started: no link registers from now on.
    started: bool,
    /// Links registered and not yet dropped, plus one while a cancel is RUNNING its links'
    /// cancels (upstream's `execution_finished_notifier`), so a concurrent cancel cannot return
    /// before those have finished.
    active: usize,
    /// The links have been cancelled.
    cancelled: bool,
    /// The link whose engine the running cancel is telling, off the list, where it lay: it may be
    /// dropped or moved under the telling (its engine's end of the get lets it go), and hands the
    /// cancel its over then ([`TokenLink::hand_over`]).
    telling: Option<NonNull<TokenLink>>,
    /// The link `telling` named handed the cancel its over: the cancel tells its engine it is
    /// over once it told the cancel, so an engine is never told a cancel after the over.
    over_handed: bool,
}

// SAFETY: the links `head` reaches are `Sync`, and the list is read and changed only under the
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
                    telling: None,
                    over_handed: false,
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

    /// Lock. A holder that panics lets the port's lock go as it was left, and
    /// every critical section here leaves `Inner` consistent before it can panic.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock()
    }

    /// Whether the links have been cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// Cancel: cancel every registered link's get, then wait until every registered link has been
    /// dropped.
    pub fn cancel(&self) {
        self.cancel_without_waiting();
        let mut inner = self.lock();
        while inner.active > 0 {
            inner = self.idle.wait(inner);
        }
    }

    /// Cancel every registered link's get, as [`Self::cancel`] does, and return without waiting
    /// for the links to be dropped: for a caller inside a call that a registered link's drop
    /// follows (its get's own callback, below on this stack) or under a lock the gets' calls take,
    /// whose wait would be for itself. Each link is dropped as its get's calls end, and what the
    /// get reaches stands until then by a count of its own. A cancel started before this one runs
    /// its links' cancels on its own thread, and this one returns at once.
    // One body for both forms.
    #[inline(never)]
    pub fn cancel_without_waiting(&self) {
        // This call cancels the fans; the group is held open meanwhile.
        if !self.enter(None) {
            return;
        }
        // One link at a time, taken off the list under the lock and its engine told after it:
        // once off the list the link is not touched again here, since its cancel may end its get
        // and give back the place it lies in.
        while let Some(target) = self.take_first() {
            // SAFETY: `target` is this call's own copy.
            unsafe { tell(&target, false) };
            let handed = {
                let mut inner = self.lock();
                inner.telling = None;
                core::mem::take(&mut inner.over_handed)
            };
            if handed {
                // SAFETY: as above.
                unsafe { tell(&target, true) };
            }
        }
        let mut inner = self.lock();
        inner.cancelled = true;
        // The count `enter` took above.
        self.leave(inner);
    }

    /// Join the token's group, counted until it leaves ([`Self::leave`]): a cancel that begins
    /// (`by` none), which marks the token started, or the link `by` names, put at the head of
    /// the list. `false`, nothing changed, once a cancel has begun.
    // Out of line: a registration and the start of a cancel join by this one body.
    #[inline(never)]
    fn enter(&self, by: Option<NonNull<TokenLink>>) -> bool {
        let mut inner = self.lock();
        if inner.started {
            return false;
        }
        match by {
            None => inner.started = true,
            Some(link) => {
                // SAFETY: a link's place in the list is written under its token's lock, held
                // here; the link registering lies where it stays and is not shared yet.
                unsafe {
                    *link.as_ref().link.get() = Link {
                        next: inner.head,
                        linked: true,
                        over_handed: false,
                    };
                }
                inner.head = Some(link);
            }
        }
        inner.active = inner.active.saturating_add(1);
        true
    }

    /// Leave the token's group under its lock, held as `inner`, as a link's drop and the end of
    /// a cancel do: a cancel waiting for the group is woken once none is left in it.
    // Out of line: a link's drop and the end of a cancel leave by this one body.
    #[inline(never)]
    fn leave(&self, mut inner: MutexGuard<'_, Inner>) {
        inner.active = inner.active.saturating_sub(1);
        if inner.active == 0 {
            self.idle.notify_all();
        }
    }

    /// Take the first registered link off the list, as the link the cancel is telling, answering
    /// what ends its get; `None` once the list is empty.
    fn take_first(&self) -> Option<Option<(Canceller, FanKey)>> {
        let mut inner = self.lock();
        let node = inner.head?;
        // SAFETY: a listed link stands until its drop unlinks it, which takes this lock.
        let listed = unsafe { node.as_ref() };
        // SAFETY: a link's place in the list is read and written only under its token's lock,
        // held here.
        let link = unsafe { &mut *listed.link.get() };
        inner.head = link.next.take();
        link.linked = false;
        inner.telling = Some(node);
        Some(listed.target())
    }

    /// Links registered and not yet dropped, plus a running cancel. For tests and diagnostics.
    pub fn active(&self) -> usize {
        self.lock().active
    }
}

/// The token a link is registered on: one its handles share, or one lying in its owner's place.
pub struct TokenRef(Held);

enum Held {
    Shared(Strong<CancellationToken>),
    Placed(NonNull<CancellationToken>),
}

impl TokenRef {
    /// A token the program's handles share; the link holds one more of them.
    pub fn shared(token: Strong<CancellationToken>) -> Self {
        Self(Held::Shared(token))
    }

    /// A token lying in its owner's place, as a querier's does.
    ///
    /// # Safety
    /// `token` does not move, and is not dropped until every link registered on it has been
    /// dropped: its owner cancels it, which waits for them, before letting it go.
    pub unsafe fn placed(token: &CancellationToken) -> Self {
        Self(Held::Placed(NonNull::from(token)))
    }

    fn get(&self) -> &CancellationToken {
        match &self.0 {
            Held::Shared(token) => token,
            // SAFETY: `placed`'s caller keeps the token standing while a link holds it.
            Held::Placed(token) => unsafe { token.as_ref() },
        }
    }
}

/// What the engine of a link knows the link's get by, named by that engine as the link is
/// registered ([`TokenLink::register`]) and handed back to it when the get is cancelled or the link
/// is over: the get's row where the engine keeps one ([`Self::of_row`]), whose generation tells a
/// later get in the same row apart, or a serial of its own ([`Self::serial`]). A link's place is
/// given back with its get and may hold the next get's link, so a cancel still running for the
/// first must not name the second: either form tells them apart.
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

    /// A key no other serial is, for an engine that keeps no row of the link's get to name it by.
    pub fn serial() -> Self {
        Self(SERIALS.with(|next| {
            *next = next.wrapping_add(1).max(1);
            *next
        }))
    }
}

/// The engine end of a link's cancellation: the engine that issued the get ends it.
pub trait FanCanceller: Send + Sync {
    /// End the get the engine named `key` as the link was registered, every leg of it still
    /// pending; nothing for a get the engine ended already. Called with no lock of the link's or
    /// its token's held, at any time from the registration on (while the get is still being issued
    /// among them), and possibly more than once for one link.
    fn cancel_fan(&self, key: FanKey);

    /// The link of `key` is dropped, cancelled or not: forget whatever is kept for it. An engine
    /// whose pending legs end before their link does keeps nothing past them, which is the
    /// provided answer.
    fn fan_over(&self, key: FanKey) {
        let _ = key;
    }
}

/// What names a session's engine in the table of engines its own crate keeps, which keeps nothing
/// of the engine standing: a row and the generation the row was at when the engine was put in it.
/// The port only hands it back to that crate ([`Canceller::Engine`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineAt {
    /// The row of the table, null for none: a pointer and not an address, so that the crate that
    /// reads the row through it still may.
    pub row: *const (),
    /// The generation of the row the engine was put in at.
    pub generation: u32,
}

// SAFETY: the name is copied and compared, and nothing here reads through `row`; the crate that
// does answers for the row it named and for what it reads there.
unsafe impl Send for EngineAt {}
// SAFETY: as for `Send`.
unsafe impl Sync for EngineAt {}

/// What a link tells the engine that ends its get's legs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanEnd {
    /// The get was cancelled: end its legs ([`FanCanceller::cancel_fan`]).
    Cancel(FanKey),
    /// The link was dropped ([`FanCanceller::fan_over`]).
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

/// The engine end a link names: one that stands for the whole process, or a session's
/// engine named in its crate's table ([`EngineAt`]), which keeps nothing of the engine standing
/// and reaches nothing once its session closed.
#[derive(Clone, Copy)]
pub enum Canceller {
    /// A canceller of the process's, which every engine of a kind shares.
    Static(&'static dyn FanCanceller),
    /// The engine `at` names, told a link's end by `ends`, its crate's: under a count of the
    /// engine taken for the call while its session is open, and not at all once it closed.
    Engine {
        /// The engine, in its crate's table.
        at: EngineAt,
        /// What reaches the engine `at` names and tells it the end.
        ends: fn(EngineAt, FanEnd),
    },
}

/// Tell the engine `target` names the end of the get of its key, the link's over where `over`
/// and its cancel otherwise: at once for a static canceller, through its crate for an engine's.
/// Nothing for a link that names no engine.
///
/// # Safety
/// `target` is readable, and written by nothing, until it is read here, before the engine is
/// told: a link's own may go with its get while the engine ends it, so it is a pointer and no
/// reference held over the call.
// Out of line: a cancel, a link's drop and an owner's cancel tell by this one body, which reads
// whether the link names an engine too.
#[inline(never)]
unsafe fn tell(target: *const Option<(Canceller, FanKey)>, over: bool) {
    // SAFETY: the caller's.
    let Some((canceller, key)) = (unsafe { *target }) else {
        return;
    };
    let end = if over {
        FanEnd::Over(key)
    } else {
        FanEnd::Cancel(key)
    };
    match canceller {
        Canceller::Static(canceller) => end.tell(canceller),
        Canceller::Engine { at, ends } => ends(at, end),
    }
}

/// A link's place in its token's list, read and written under the token's lock.
struct Link {
    next: Option<NonNull<TokenLink>>,
    linked: bool,
    /// The link handed its over to the cancel telling it ([`TokenLink::hand_over`]).
    over_handed: bool,
}

impl Link {
    const UNLISTED: Self = Self {
        next: None,
        linked: false,
        over_handed: false,
    };
}

/// A get's registration on its token: the get's place in the token's list, and what ends the get
/// when the token is cancelled, the engine that issued it and the key it knows the get by. The
/// link keeps nothing of the get's state: the engine ends a get it finds standing, whenever the
/// cancel comes (while the get is still being issued among them), and nothing for one it ended
/// already.
pub struct TokenLink {
    /// What ends the link's get, written once by its owner before the link is shared (as it is
    /// registered, or as it is made for no token), and read after.
    target: UnsafeCell<Option<(Canceller, FanKey)>>,
    /// The token this link is registered on; written once by its owner as it registers the link,
    /// and read in its drop.
    token: UnsafeCell<Option<TokenRef>>,
    link: UnsafeCell<Link>,
}

// SAFETY: `link` is read and written only under the token's lock; `target` and `token` are
// written by `register`, whose caller has the link to itself, and only read after.
unsafe impl Send for TokenLink {}
// SAFETY: as `Send`'s.
unsafe impl Sync for TokenLink {}

impl Default for TokenLink {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenLink {
    /// A link on no token that names no engine yet, for a get whose key is known only once it
    /// lies where it stays ([`Self::register`]).
    pub const fn new() -> Self {
        Self {
            target: UnsafeCell::new(None),
            token: UnsafeCell::new(None),
            link: UnsafeCell::new(Link::UNLISTED),
        }
    }

    /// A link on no token that names `canceller` and `key`: what an engine cancels a get by
    /// that no token reaches ([`Self::cancel`]), as an owner's undeclaration does.
    pub const fn to(canceller: Canceller, key: FanKey) -> Self {
        Self {
            target: UnsafeCell::new(Some((canceller, key))),
            token: UnsafeCell::new(None),
            link: UnsafeCell::new(Link::UNLISTED),
        }
    }

    /// Register the link on `token`, naming `canceller` and `key` as what ends its get, before
    /// any leg is issued. `false` when the token has already started cancelling: the caller then
    /// fails the get without issuing it.
    ///
    /// # Safety
    /// Called once, by the link's owner before it shares the link; the link does not move from
    /// here until it is dropped or taken off its token's list ([`Self::leave_token`]).
    pub unsafe fn register(&self, token: TokenRef, canceller: Canceller, key: FanKey) -> bool {
        // SAFETY: the caller's: nothing else reaches the link's target or its token slot yet.
        unsafe { *self.target.get() = Some((canceller, key)) };
        let slot = self.token.get();
        // SAFETY: as above.
        let token = unsafe { (*slot).insert(token) }.get();
        let linked = token.enter(Some(NonNull::from(self)));
        if !linked {
            // Let go of the token after its lock: this may be its last handle.
            // SAFETY: as above.
            drop(unsafe { (*slot).take() });
        }
        linked
    }

    /// What ends the link's get, once named.
    fn target(&self) -> Option<(Canceller, FanKey)> {
        // SAFETY: written only by the owner before the link was shared.
        unsafe { *self.target.get() }
    }

    /// The key the link's engine knows its get by, once named.
    pub fn key(&self) -> Option<FanKey> {
        self.target().map(|(_, key)| key)
    }

    /// Cancel the link's get through its engine, as its token's cancel does: for an owner that
    /// ends the gets it asked with no token. Nothing for a link that names no engine.
    pub fn cancel(&self) {
        // SAFETY: written only by the owner before the link was shared.
        unsafe { tell(self.target.get(), false) };
    }

    /// Take the link off its token's list where it lies, the token's count of it kept until its
    /// drop: what the holder of a link registered where it lay does before it moves the link, as a
    /// table moves a row it retired out of its slot to let it go. The token reaches a listed link
    /// by where it lies, so a later cancel reaches nothing of the moved one, and still waits for
    /// its drop. A link a running cancel is telling hands it its over (`Self::hand_over`). A
    /// link not listed (registered on no token, or taken off already) is left as it is. Called
    /// where nothing writes the link's token, which is written only by [`Self::register`], before
    /// the link is shared, and by its drop.
    pub fn leave_token(&self) {
        // SAFETY: as said above, nothing writes the token slot while the link is shared.
        let Some(token) = (unsafe { &*self.token.get() }).as_ref() else {
            return;
        };
        let mut inner = token.get().lock();
        self.unlink(&mut inner.head);
        self.hand_over(&mut inner);
    }

    /// Hand the cancel telling this link's engine the link's over, where it is that cancel's
    /// link, under the token's lock, which the caller holds as `inner`: from here the cancel
    /// tells it, after the cancel, and the link reaches nothing of the token's but its count.
    /// Whether the link's over is the cancel's to tell, this call's or an earlier one's.
    fn hand_over(&self, inner: &mut Inner) -> bool {
        // SAFETY: the link's place is read and written under the token's lock, which the caller
        // holds.
        let link = unsafe { &mut *self.link.get() };
        if inner.telling == Some(NonNull::from(self)) {
            // The link may move from where the cancel took it: nothing names that place now.
            inner.telling = None;
            inner.over_handed = true;
            link.over_handed = true;
        }
        link.over_handed
    }

    /// Take the link off the list `head` begins, its token's, read under that token's lock, which
    /// the caller holds; nothing when it is not listed.
    fn unlink(&self, head: &mut Option<NonNull<Self>>) {
        let me: *const Self = self;
        let link = self.link.get();
        // SAFETY: the links are read and written under the token's lock, which the caller holds,
        // and a listed link stands where it lies until it is taken off the list.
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
}

impl Drop for TokenLink {
    fn drop(&mut self) {
        // The target is read, not taken: a cancel that lists the link may be reading it under the
        // token's lock.
        let token = self.token.get_mut().take();
        // A link dropped while its cancel is told is told over by that cancel, after the cancel,
        // which holds the group open until then: the link leaves it at once.
        let told_by_the_cancel = token.as_ref().is_some_and(|token| {
            let token = token.get();
            let mut inner = token.lock();
            self.unlink(&mut inner.head);
            let told = self.hand_over(&mut inner);
            if told {
                token.leave(inner);
            }
            told
        });
        if !told_by_the_cancel {
            // Its engine forgets whatever it kept for the get.
            // SAFETY: the link's owner wrote it before it shared the link, and nothing writes it
            // after.
            unsafe { tell(self.target.get(), true) };
            // The count `register` took for this link, given back once its engine was told it is
            // over, so a waiting cancel returns after that.
            if let Some(token) = &token {
                let token = token.get();
                token.leave(token.lock());
            }
        }
        // Let go of the token after its lock: this may be its last handle.
        drop(token);
    }
}

/// The link of a get asked under `token` ([`crate::SessionApi::issue_get`]), in a box of its own and
/// registered on it naming `canceller` under a serial of its own ([`FanKey::serial`]), for an
/// engine that keeps the get's legs on the heap and no row of the get to keep the link in:
/// `Ok(None)` for a get of no token, [`crate::Refusal::Cancelled`] when the token started
/// cancelling already, and [`crate::Refusal::NoRoom`] when the heap has no room for the link. The
/// engine holds the link until after the get's callback is let go of, so a cancel waiting on it
/// returns after the callback's drop.
pub fn fan_on(
    token: Option<TokenRef>,
    canceller: Canceller,
) -> Result<Option<Strong<TokenLink>>, crate::Refusal> {
    let Some(token) = token else {
        return Ok(None);
    };
    let link = Strong::new_at(
        Lent::try_boxed().map_err(|NoPlace| crate::Refusal::NoRoom)?,
        TokenLink::new(),
    );
    // SAFETY: the link lies in its box, which does not move until its last count drops it, and no
    // engine has it yet.
    if unsafe { link.register(token, canceller, FanKey::serial()) } {
        Ok(Some(link))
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
    use wz_host_sync::model::{check, scope};

    /// An engine that writes down what it was asked to do, by link.
    #[derive(Default)]
    struct Seen {
        asked: Mutex<Vec<(FanKey, &'static str)>>,
        grown: Condvar,
    }

    impl FanCanceller for Seen {
        fn cancel_fan(&self, key: FanKey) {
            self.write((key, "cancel"));
        }
        fn fan_over(&self, key: FanKey) {
            self.write((key, "over"));
        }
    }

    impl Seen {
        fn write(&self, asked: (FanKey, &'static str)) {
            self.asked.lock().push(asked);
            self.grown.notify_all();
        }

        fn taken(&self) -> Vec<(FanKey, &'static str)> {
            (*self.asked.lock()).clone()
        }

        /// Wait until the engine was asked `count` things.
        fn wait_for(&self, count: usize) {
            let mut asked = self.asked.lock();
            while asked.len() < count {
                asked = self.grown.wait(asked);
            }
        }
    }

    /// A stand-in engine for the whole test process, as a static canceller is: each test's own.
    fn engine() -> &'static Seen {
        Box::leak(Box::default())
    }

    fn canceller_of(engine: &'static Seen) -> Canceller {
        Canceller::Static(engine)
    }

    /// A link in a box of its own, registered on `token` naming `engine`.
    fn registered(token: &Strong<CancellationToken>, engine: &'static Seen) -> Strong<TokenLink> {
        fan_on(Some(TokenRef::shared(token.clone())), canceller_of(engine))
            .expect("a fresh token registers")
            .expect("a token's get has a link")
    }

    /// A registered link's get is cancelled through the engine it names, by its key, and the
    /// token's `cancel` does not return until the link is dropped; a cancelled token refuses the
    /// next registration, under every schedule of the two threads. Turned red by a cancel that
    /// returns before the link's drop, or that does not reach the link's engine.
    #[test]
    fn a_registered_link_is_cancelled_through_its_engine_and_waited_for() {
        check(|| {
            let token = CancellationToken::new().expect("a token place is free");
            let engine = engine();
            let link = registered(&token, engine);
            let key = link.key().expect("named as it registered");
            assert_eq!(token.active(), 1);
            let order = Mutex::new(Vec::new());
            scope(|s| {
                s.spawn(|| {
                    token.cancel();
                    order.lock().push("cancel returned");
                });
                engine.wait_for(1);
                order.lock().push("link dropped");
                drop(link);
            });
            assert_eq!(*order.lock(), vec!["link dropped", "cancel returned"]);
            assert_eq!(engine.taken(), vec![(key, "cancel"), (key, "over")]);
            assert!(token.is_cancelled());
            assert_eq!(token.active(), 0);
            assert!(matches!(
                fan_on(Some(TokenRef::shared(token.clone())), canceller_of(engine)),
                Err(crate::Refusal::Cancelled)
            ));
        });
    }

    /// A link taken off its token's list where it lies is reached by no later cancel of the token,
    /// so it may move, and the token still counts it until its drop; a link of the same token left
    /// on the list is cancelled. The CONTROL is that link. Turned red by a `leave_token` that
    /// leaves the link listed (the cancel tells its engine), or that gives back its count (the
    /// token falls idle before the moved link's drop).
    #[test]
    fn a_link_taken_off_its_token_is_not_reached_and_is_still_counted() {
        let token = CancellationToken::new().expect("a token place is free");
        let engine = engine();
        let left = Box::new(TokenLink::new());
        let listed = Box::new(TokenLink::new());
        let (left_key, listed_key) = (FanKey::serial(), FanKey::serial());
        // SAFETY: each link lies in its box and moves only once taken off the list.
        unsafe {
            assert!(left.register(
                TokenRef::shared(token.clone()),
                canceller_of(engine),
                left_key
            ));
            assert!(listed.register(
                TokenRef::shared(token.clone()),
                canceller_of(engine),
                listed_key
            ));
        }
        assert_eq!(token.active(), 2);
        left.leave_token();
        left.leave_token();
        let moved: TokenLink = *left;
        token.cancel_without_waiting();
        assert_eq!(
            engine.taken(),
            vec![(listed_key, "cancel")],
            "CONTROL: the listed link's engine is told, the moved one's is not"
        );
        assert_eq!(token.active(), 2, "both are counted until their drop");
        drop(listed);
        assert_eq!(token.active(), 1);
        drop(moved);
        assert_eq!(
            token.active(),
            0,
            "the moved link's drop gives its count back"
        );
    }

    /// A cancel that lands after the link's get was retired, the link off the list and not yet
    /// dropped, tells its engine nothing, and its wait still ends once the link is dropped: the
    /// retirement is the get's end, and the drop the count's. Turned red by a cancel that ends the
    /// retired get again (the engine is told a cancel), that returns before the drop, or that
    /// waits past it (a deadlock of the schedule).
    #[test]
    fn a_cancel_after_its_get_retired_tells_nothing_and_waits_for_the_drop() {
        check(|| {
            let token = CancellationToken::new().expect("a token place is free");
            let engine = engine();
            let link = registered(&token, engine);
            let key = link.key().expect("named as it registered");
            // The get's row retired: the link left the list, the token still counts it.
            link.leave_token();
            let order = Mutex::new(Vec::new());
            scope(|s| {
                s.spawn(|| {
                    token.cancel();
                    order.lock().push("cancel returned");
                });
                order.lock().push("link dropped");
                drop(link);
            });
            assert_eq!(*order.lock(), vec!["link dropped", "cancel returned"]);
            assert_eq!(engine.taken(), vec![(key, "over")], "no cancel was told");
            assert_eq!(token.active(), 0);
        });
    }

    /// A get of no token is given no link; one asked under a token gets a link registered on it,
    /// counted by the token until the link's drop; one whose token was cancelled already is
    /// refused as cancelled. Turned red by a link made for a get of no token, a link left
    /// unregistered, or a cancelled token read as want of room.
    #[test]
    fn a_gets_token_gives_it_a_registered_link_or_refuses_it_cancelled() {
        let engine = engine();
        assert!(matches!(fan_on(None, canceller_of(engine)), Ok(None)));
        let token = CancellationToken::new().expect("a token place is free");
        let link = registered(&token, engine);
        assert_eq!(token.active(), 1, "the link is registered");
        drop(link);
        assert_eq!(token.active(), 0);
        token.cancel();
        assert!(matches!(
            fan_on(Some(TokenRef::shared(token.clone())), canceller_of(engine)),
            Err(crate::Refusal::Cancelled)
        ));
        assert_eq!(token.active(), 0, "a refused get registered nothing");
    }

    /// A cancel that does not wait cancels every registered link's get through its engine and
    /// returns with a link still standing; the link's drop later closes the token's group as it
    /// would have under a waiting cancel. Turned red by a cancel without waiting that waits for the
    /// links (a deadlock, as the thread that would drop the link is the one that waits) or that
    /// leaves a get uncancelled.
    #[test]
    fn a_cancel_without_waiting_returns_before_its_links_are_dropped() {
        check(|| {
            let token = CancellationToken::new().expect("a token place is free");
            let engine = engine();
            let link = registered(&token, engine);
            let key = link.key().expect("named as it registered");
            token.cancel_without_waiting();
            assert_eq!(engine.taken(), vec![(key, "cancel")]);
            assert_eq!(token.active(), 1, "the link stands");
            drop(link);
            assert_eq!(engine.taken(), vec![(key, "cancel"), (key, "over")]);
            assert!(token.is_cancelled());
            assert_eq!(token.active(), 0, "the link's drop closed the group");
        });
    }

    /// Links lying in places of their own, on a token lying in its owner's: one dropped from the
    /// middle of the list is unlinked, and the cancel reaches exactly the others, each told over
    /// once its cancel was told. The last cancel may still be told as the links are dropped, so
    /// the two overs come in either order. Turned red by an unlink that leaves the dropped link on
    /// the list.
    #[test]
    fn a_link_dropped_from_the_middle_is_off_its_tokens_list() {
        check(|| {
            let token = CancellationToken::new().expect("a token place is free");
            let engine = engine();
            let canceller = canceller_of(engine);
            let mut links: Vec<Box<TokenLink>> = (0..3).map(|_| Box::default()).collect();
            let keys: Vec<FanKey> = links.iter().map(|_| FanKey::serial()).collect();
            for (link, key) in links.iter().zip(&keys) {
                // SAFETY: each link is its box's and is not moved; the token is dropped after them.
                assert!(unsafe { link.register(TokenRef::placed(&token), canceller, *key) });
            }
            assert_eq!(token.active(), 3);
            drop(links.remove(1));
            assert_eq!(token.active(), 2);
            assert_eq!(engine.taken(), vec![(keys[1], "over")]);
            scope(|s| {
                s.spawn(|| token.cancel());
                engine.wait_for(3);
                drop(links);
            });
            let taken = engine.taken();
            assert_eq!(
                taken[..3],
                [(keys[1], "over"), (keys[2], "cancel"), (keys[0], "cancel")]
            );
            assert_eq!(taken.len(), 5);
            for key in [keys[0], keys[2]] {
                assert!(taken[3..].contains(&(key, "over")), "{key:?} is over");
            }
            assert_eq!(token.active(), 0);
        });
    }

    /// A token cancelled twice tells each link's engine once, and a link named by its engine as
    /// it registered hands that engine back the row it named: the key is the engine's, not the
    /// link's. The CONTROL is the row word read back off the key. Turned red by a second cancel
    /// that reaches the engine again, or by a link that names itself (its address or a serial of
    /// its own) in place of the engine's key.
    #[test]
    fn a_token_cancelled_twice_tells_its_links_engine_the_row_once() {
        let key = FanKey::of_row(0x0002_0005);
        assert_eq!(key.row(), 0x0002_0005, "CONTROL: the key holds its row");
        let token = CancellationToken::new().expect("a token place is free");
        let engine = engine();
        let link = Box::new(TokenLink::new());
        // SAFETY: the link lies in its box and is dropped before the token.
        assert!(unsafe {
            link.register(TokenRef::shared(token.clone()), canceller_of(engine), key)
        });
        token.cancel_without_waiting();
        token.cancel_without_waiting();
        assert_eq!(engine.taken(), vec![(key, "cancel")]);
        drop(link);
        assert_eq!(engine.taken(), vec![(key, "cancel"), (key, "over")]);
    }

    /// A link on no token, naming an engine of its own, is cancelled by its owner through that
    /// engine and tells it over at its drop; a link that names no engine tells nobody. Turned red
    /// by an owner's cancel that does not reach the engine, or a drop that does not forget.
    #[test]
    fn a_link_of_no_token_is_cancelled_by_its_owner_through_its_engine() {
        let engine = engine();
        let key = FanKey::serial();
        let link = TokenLink::to(canceller_of(engine), key);
        link.cancel();
        drop(link);
        assert_eq!(engine.taken(), vec![(key, "cancel"), (key, "over")]);
        let unnamed = TokenLink::new();
        unnamed.cancel();
        drop(unnamed);
        assert_eq!(engine.taken().len(), 2, "no engine was told");
    }

    /// An engine whose end of a cancelled get lets the get's link go within the telling, as a
    /// session's engine does as it retires the get's row, before it writes the cancel down: where
    /// it lay, or, when `moves`, after taking it off its token and moving it, as the tables move a
    /// retired row out of its slot.
    #[derive(Default)]
    struct DropsInTell {
        seen: Seen,
        link: Mutex<Option<Box<TokenLink>>>,
        moves: bool,
    }

    impl FanCanceller for DropsInTell {
        fn cancel_fan(&self, key: FanKey) {
            let mut slot = self.link.lock();
            // The box is not moved while its link is on the token: a move of a box claims its
            // contents whole, and the token still reaches the link by the place it registered.
            if self.moves {
                if let Some(link) = slot.as_deref() {
                    link.leave_token();
                }
                if let Some(link) = slot.take() {
                    let moved: TokenLink = *link;
                    drop(moved);
                }
            } else {
                *slot = None;
            }
            drop(slot);
            self.seen.cancel_fan(key);
        }
        fn fan_over(&self, key: FanKey) {
            self.seen.fan_over(key);
        }
    }

    /// A link its engine lets go of while it is told the cancel, where it lay or moved first, is
    /// told over by the cancel after the cancel, once, and the cancel waits for that: an engine is
    /// never told a cancel after the over that let it forget the get. Turned red by a drop that
    /// tells the over itself (the engine writes it down before the cancel, or twice), or a cancel
    /// that never tells it (no over at all).
    #[test]
    fn a_link_dropped_while_its_cancel_is_told_is_told_over_after_the_cancel() {
        for moves in [false, true] {
            let token = CancellationToken::new().expect("a token place is free");
            let engine: &'static DropsInTell = Box::leak(Box::new(DropsInTell {
                moves,
                ..DropsInTell::default()
            }));
            let key = FanKey::serial();
            let mut slot = engine.link.lock();
            let link = slot.insert(Box::new(TokenLink::new()));
            // SAFETY: the link lies in its box, in the engine's slot, until the engine moves it
            // off its token.
            assert!(unsafe {
                link.register(
                    TokenRef::shared(token.clone()),
                    Canceller::Static(engine),
                    key,
                )
            });
            drop(slot);
            token.cancel();
            assert_eq!(
                engine.seen.taken(),
                vec![(key, "cancel"), (key, "over")],
                "moved: {moves}"
            );
            assert_eq!(token.active(), 0);
        }
    }

    /// A registration its token refuses, a cancel having begun, takes no count of the token and
    /// lets go of the handle it was given at once, and its link's drop leaves the token's count as
    /// it found it, a link still standing counted. The CONTROL is the standing link's count. Turned
    /// red by a refusal that counts the link (the count rises), keeps the handle (the token's
    /// handles stay two) or a drop of the refused link that gives back a count it never took.
    #[test]
    fn a_refused_registration_takes_no_count_and_lets_go_of_its_token() {
        let token = CancellationToken::new().expect("a token place is free");
        let engine = engine();
        let standing = registered(&token, engine);
        token.cancel_without_waiting();
        assert_eq!(token.active(), 1, "CONTROL: the standing link is counted");
        let refused = Box::new(TokenLink::new());
        let key = FanKey::serial();
        // SAFETY: the link lies in its box and is dropped before the token.
        let linked =
            unsafe { refused.register(TokenRef::shared(token.clone()), canceller_of(engine), key) };
        assert!(!linked, "a cancel began: the registration is refused");
        assert_eq!(token.active(), 1, "the refused link is not counted");
        assert_eq!(
            Strong::strong_count(&token),
            2,
            "the refused link let go of its handle: this one's and the standing link's are left"
        );
        drop(refused);
        assert_eq!(token.active(), 1, "its drop gives back nothing");
        assert!(
            !engine.taken().contains(&(key, "cancel")),
            "the refused link's get is cancelled by no one"
        );
        drop(standing);
        assert_eq!(token.active(), 0);
    }

    /// An engine that cancels the token again while it is told the first cancel, and reads it.
    #[derive(Default)]
    struct CancelsInTell {
        seen: Seen,
        token: Mutex<Option<Strong<CancellationToken>>>,
        read: Mutex<Option<bool>>,
    }

    impl FanCanceller for CancelsInTell {
        fn cancel_fan(&self, key: FanKey) {
            if let Some(token) = self.token.lock().take() {
                token.cancel_without_waiting();
                *self.read.lock() = Some(token.is_cancelled());
            }
            self.seen.cancel_fan(key);
        }
        fn fan_over(&self, key: FanKey) {
            self.seen.fan_over(key);
        }
    }

    /// A cancel begun while another tells its links returns at once and tells no link again, and
    /// the token reads as cancelled only once the first has told every link. The CONTROL is the
    /// one cancel the link's engine is told. Turned red by a cancel that does not see the one
    /// begun (it marks the token cancelled under the first's telling, or tells again).
    #[test]
    fn a_cancel_begun_inside_another_cancels_telling_returns_at_once() {
        let token = CancellationToken::new().expect("a token place is free");
        let engine: &'static CancelsInTell = Box::leak(Box::default());
        *engine.token.lock() = Some(token.clone());
        let key = FanKey::serial();
        let link = Box::new(TokenLink::new());
        // SAFETY: the link lies in its box and is dropped before the token.
        assert!(unsafe {
            link.register(
                TokenRef::shared(token.clone()),
                Canceller::Static(engine),
                key,
            )
        });
        token.cancel_without_waiting();
        assert_eq!(
            engine.seen.taken(),
            vec![(key, "cancel")],
            "CONTROL: the link's engine is told once"
        );
        assert_eq!(
            *engine.read.lock(),
            Some(false),
            "not cancelled while the first cancel tells"
        );
        assert!(token.is_cancelled());
        assert_eq!(token.active(), 1, "the link is counted until its drop");
        drop(link);
        assert_eq!(engine.seen.taken(), vec![(key, "cancel"), (key, "over")]);
        assert_eq!(token.active(), 0);
    }

    /// What the engine-end canceller was told, with the engine it named.
    static TOLD: Mutex<Vec<(EngineAt, FanEnd)>> = Mutex::new(Vec::new());

    fn told(at: EngineAt, end: FanEnd) {
        TOLD.lock().push((at, end));
    }

    /// A link naming an engine in its crate's table hands that crate the name and the end: a
    /// cancel as a cancel of the link's key, a drop as the link being over. Turned red by an
    /// engine end told of the wrong engine, or the two ends swapped.
    #[test]
    fn an_engine_named_in_its_crates_table_is_told_the_links_end_through_its_crate() {
        let row = 3_u32;
        let at = EngineAt {
            row: core::ptr::from_ref(&row).cast(),
            generation: 8,
        };
        let key = FanKey::of_row(0x0003_0007);
        let link = TokenLink::to(Canceller::Engine { at, ends: told }, key);
        link.cancel();
        drop(link);
        assert_eq!(
            *TOLD.lock(),
            vec![(at, FanEnd::Cancel(key)), (at, FanEnd::Over(key))]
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
