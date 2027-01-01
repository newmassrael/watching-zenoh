// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The holders of a session's engine. The engine lies in its session's own arena, counted by its
//! holders there ([`EngineHold`]), so the open takes no memory of the heap for it. In a build that
//! keeps the process's table of engines (`engine-rows`) it is reached without being held
//! (`EngineHandle`) through the row of the table it was put in at its open (`super::reach`), which
//! its close takes it out of, so a handle kept past the close reaches nothing, whatever still holds
//! the engine.

use core::ops::Deref;
#[cfg(feature = "threads")]
use core::ptr::NonNull;
use wz_capi_port::EngineCallbacks;

#[cfg(any(feature = "engine-rows", test))]
use wz_capi_port::EngineHolder;
use wz_own::RetiresFirst;
use wz_runtime_coop::kept::{KeptHold, Shared, SharedWeak};

#[cfg(any(feature = "engine-rows", test))]
use super::ReachEngine;
use super::{ClockSource, CoopLinks, Session};

/// A holder of a session's engine: cloning takes a count of the engine, dropping gives it back,
/// and the last holder drops the engine where it lies and gives the session's arena back.
pub struct EngineHold<E>(Shared<E>);

impl<E> EngineHold<E> {
    /// The holder `shared` is, of an engine the open placed.
    pub(super) fn of(shared: Shared<E>) -> Self {
        Self(shared)
    }

    /// Count the holder promised of the engine `this` holds in place of this one
    /// ([`Shared::keep_promise`]).
    ///
    /// # Safety
    /// As [`Shared::keep_promise`]'s.
    pub(super) unsafe fn keep_promise(this: Self) {
        // SAFETY: the caller's.
        unsafe { Shared::keep_promise(this.0) }
    }

    /// Where the engine lies.
    pub fn as_ptr(this: &Self) -> *const E {
        Shared::as_ptr(&this.0).as_ptr().cast_const()
    }

    /// Whether the two hold the same engine.
    pub fn ptr_eq(this: &Self, other: &Self) -> bool {
        Shared::ptr_eq(&this.0, &other.0)
    }

    /// A holder of the engine `this` names, taken while one of its holders is left: `None` for a
    /// copy of a holder that counts nothing (what the row of an entity names its session's engine
    /// by) once the last let go. The memory the engine lies in stands for the call.
    pub fn standing(this: &Self) -> Option<Self> {
        // SAFETY: the engine is the value of a `Shared`, whose place stands: a holder that counts
        // keeps it, and one that does not is read while its memory is kept, as said above.
        unsafe { Shared::retain_live(Shared::as_ptr(&this.0)) }.map(Self)
    }

    /// How many holders the engine has now, `this` among them.
    pub fn holders(this: &Self) -> usize {
        Shared::holders(&this.0)
    }
}

impl<E: wz_capi_port::SessionApi> EngineHold<E> {
    /// This holder, handed to a closure's let-go, which gives it back after the closure's C drop:
    /// a background entity's or a get's hold of its session, as zenoh-pico's callbacks in flight
    /// hold theirs, counted in the engine's one count.
    pub fn into_let_go(this: Self) -> wz_capi_port::LetGo {
        /// The holder handed out, given back.
        ///
        /// # Safety
        /// `count` is the count of one holder handed out, given back once.
        unsafe fn give_back(count: *mut core::ffi::c_void) {
            // SAFETY: the caller's: the count is live while that holder is owed to it, and an
            // engine is sent and shared between threads, so its last holder runs on any.
            drop(unsafe { KeptHold::of(core::ptr::NonNull::new_unchecked(count.cast())) });
        }
        // The holder is owed from here by what `give_back` is handed.
        let this = core::mem::ManuallyDrop::new(this);
        // SAFETY: `give_back` takes back the one holder above, once, on any thread.
        unsafe { wz_capi_port::LetGo::new(give_back, Shared::kept(&this.0).as_ptr().cast()) }
    }

    /// Where the engine lies, fixed while it stands: what a record that lies where no holder does
    /// names the session by, read back by [`Self::hold_at`].
    pub fn address(this: &Self) -> core::ptr::NonNull<E> {
        Shared::as_ptr(&this.0)
    }

    /// A holder of the engine at `engine`, taken while one of its holders is left and its session
    /// is not closing: `None` once the session closed, or its last holder let go.
    ///
    /// # Safety
    /// `engine` is what [`Self::address`] answered of a holder of an engine of this type, and the
    /// engine's place stands for the length of the call.
    pub unsafe fn hold_at(engine: core::ptr::NonNull<E>) -> Option<Self> {
        // SAFETY: the caller's: the engine is the value of a `Shared` whose place stands.
        let held = unsafe { Shared::retain_live(engine) }.map(Self)?;
        (!wz_capi_port::SessionApi::is_closed(&*held.0)).then_some(held)
    }
}

#[cfg(wz_owners)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineHold<Session<L, C, Abi>>
{
    /// The pool's hold of the engine (`owners::Reach`), this holder's count handed over to it.
    pub(super) fn into_reach(this: Self) -> super::owners::Reach {
        super::owners::Reach::of(this.0)
    }
}

impl<E> EngineHold<E> {
    /// A holder of where the engine lies that keeps it standing no longer than its other holders
    /// do ([`EngineWeak`]).
    pub fn weak(this: &Self) -> EngineWeak<E> {
        EngineWeak(Shared::downgrade(&this.0))
    }
}

/// A holder of a session's engine that keeps nothing of the engine standing, only its session's
/// image, so the address it names is of this engine for as long as it is held: an entity's own
/// hold of its session, as zenoh-pico's entities hold theirs weakly
/// (`vendor/zenoh-pico/include/zenoh-pico/net/subscribe.h` @ `_z_session_weak_t _zn;`). The engine
/// goes with its last [`EngineHold`], its arena's memory with the last of these as well.
pub struct EngineWeak<E>(SharedWeak<E>);

impl<E> EngineWeak<E> {
    /// A holder of the engine while one is left; `None` once its last holder let go.
    pub fn hold(&self) -> Option<EngineHold<E>> {
        self.0.upgrade().map(EngineHold)
    }

    /// What `read` reads of the engine while a holder of it is left, no count taken for it where
    /// one thread runs the session (`SharedWeak::read`); `None` once its last holder let go.
    ///
    /// # Safety
    /// `read` lets go of no holder of the engine, and runs nothing that may: no call of the
    /// program's.
    #[inline(always)]
    pub unsafe fn read<R>(&self, read: impl FnOnce(&E) -> R) -> Option<R> {
        // SAFETY: the caller's.
        unsafe { self.0.read(read) }
    }

    /// Where the engine lies, whether or not it still stands.
    pub fn as_ptr(this: &Self) -> *const E {
        SharedWeak::as_ptr(&this.0).as_ptr().cast_const()
    }
}

impl<E> Clone for EngineWeak<E> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<E> Clone for EngineHold<E> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<E> Deref for EngineHold<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.0
    }
}

impl<E> AsRef<E> for EngineHold<E> {
    fn as_ref(&self) -> &E {
        &self.0
    }
}

#[cfg(any(feature = "engine-rows", test))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineHold<Session<L, C, Abi>>
{
    /// A reach of the engine that keeps nothing of it standing.
    pub fn downgrade(this: &Self) -> EngineHandle<Session<L, C, Abi>> {
        // SAFETY: the prepare wrote the field (`Session::prepare_over`), which stands while the
        // engine is held. Read by itself, as the engine of a parked session is not written whole.
        EngineHandle::reaching(unsafe { (*Self::as_ptr(this)).reach })
    }
}

/// A reach of a session's engine that keeps nothing of it standing: a row of the process's table
/// and the generation the row was at when the engine was put in it, two words copied freely.
/// It reaches the engine while the session is open and one of the engine's holders is left.
#[cfg(any(feature = "engine-rows", test))]
pub struct EngineHandle<E> {
    reach: ReachEngine<E>,
}

#[cfg(any(feature = "engine-rows", test))]
impl<E> Clone for EngineHandle<E> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(any(feature = "engine-rows", test))]
impl<E> Copy for EngineHandle<E> {}

#[cfg(any(feature = "engine-rows", test))]
impl<E> EngineHandle<E> {
    /// A handle of no engine, which reaches nothing: what a holder made with no session holds.
    pub const fn vacant() -> Self {
        Self::reaching(ReachEngine::vacant())
    }

    /// The handle of the engine `reach` reaches.
    pub(super) const fn reaching(reach: ReachEngine<E>) -> Self {
        Self { reach }
    }

    /// The two words the handle is: what a value that may keep no count of the engine keeps of
    /// it (a pico link's), handed back to [`Self::at_row`].
    #[cfg(feature = "link-accessors")]
    pub const fn at(&self) -> wz_capi_port::cancellation::EngineAt {
        self.reach.at()
    }

    /// The handle [`Self::at`] answered `at` of, which reaches its engine while that handle would.
    ///
    /// # Safety
    /// `at` is what [`Self::at`] answered of a handle of an engine of type `E` in this process,
    /// or names no row, as a vacant handle does.
    #[cfg(feature = "link-accessors")]
    pub const unsafe fn at_row(at: wz_capi_port::cancellation::EngineAt) -> Self {
        Self::reaching(ReachEngine::named(at))
    }
}

#[cfg(any(feature = "engine-rows", test))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    EngineHandle<Session<L, C, Abi>>
{
    /// A holder of the engine, while its session is open and one of its holders is left.
    pub fn upgrade(&self) -> Option<EngineHold<Session<L, C, Abi>>> {
        self.reach.reach().map(EngineHold)
    }

    /// Whether the engine's session is open: the engine is in its row and no close or step ended
    /// the session. Read from the row's mark, with no lock and no count of the engine
    /// (`ReachEngine::is_current`).
    pub fn is_open(&self) -> bool {
        self.reach.is_current()
    }

    /// Whether this is a handle of `engine`, open or closed.
    pub fn is_of(&self, engine: &Session<L, C, Abi>) -> bool {
        self.reach == engine.reach
    }
}

#[cfg(any(feature = "engine-rows", test))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> EngineHolder
    for EngineHold<Session<L, C, Abi>>
{
    type Handle = EngineHandle<Session<L, C, Abi>>;

    fn downgrade(this: &Self) -> Self::Handle {
        Self::downgrade(this)
    }

    fn upgrade(handle: &Self::Handle) -> Option<Self> {
        handle.upgrade()
    }

    /// The row's mark answers, with no lock and no count of the engine ([`EngineHandle::is_open`]).
    fn handle_closed(handle: &Self::Handle) -> bool {
        !handle.is_open()
    }

    fn ptr_eq(this: &Self, other: &Self) -> bool {
        Self::ptr_eq(this, other)
    }

    fn address(this: &Self) -> core::ptr::NonNull<Session<L, C, Abi>> {
        Self::address(this)
    }

    unsafe fn hold_at(engine: core::ptr::NonNull<Session<L, C, Abi>>) -> Option<Self> {
        // SAFETY: the caller's, which is the inherent body's.
        unsafe { Self::hold_at(engine) }
    }
}

/// What lies in the session's own places and names the engine without counting it
/// (`wz_own::Under`) is retired by the engine's last holder, with no holder left and the engine
/// whole, before the engine goes (invariant I12 of docs/design/own-kernel.md): the session closed
/// first, which lets go of the rows of its declarations and the watchers of its faces, and then
/// each object of the ABI's places that an owner still held, by the body its owner's release runs.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> RetiresFirst
    for Session<L, C, Abi>
{
    fn retire_children(&self) {
        // A session closed already is closed again, which finds nothing more to let go of.
        self.close_to_the_end();
        // What a call of the session's links left and no read did after: a place among it is not its
        // owner's still.
        #[cfg(feature = "app-transport")]
        if self.has_left() {
            self.do_left();
        }
        while let Some(orphan) =
            self.claim_place((), <Abi::Places as wz_capi_port::AbiPlaces>::take_orphan)
        {
            orphan.retire();
        }
    }

    /// A session closed while the peers of its links were still to be read to their ends stands
    /// until they are (`wz_runtime_coop::reading_out`); one in memory the program uses again from here on is
    /// waited for instead.
    #[cfg(wz_reads_out_beside)]
    fn stands_on(&self) -> bool {
        if self.lock().0.holds._state.goes_back_at_the_drop() {
            self.reading_out.wait();
        }
        self.reading_out.let_go()
    }
}

#[cfg(wz_reads_out_beside)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    wz_runtime_coop::reading_out::ReadsOut for Session<L, C, Abi>
{
    fn read_out(&self, waits: bool) -> bool {
        let reads = self.read_out_standing(waits);
        // The close returned before its last link went.
        #[cfg(feature = "link-facts")]
        if !reads {
            self.say_what_the_close_left(&mut super::direct::HoldersWait::new());
        }
        reads
    }

    fn is_node(&self, node: &[u8]) -> bool {
        self.zid.as_slice() == node
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// A holder of this engine, taken while one of its holders is left.
    #[cfg(feature = "threads")]
    pub(super) fn hold(&self) -> Option<EngineHold<Self>> {
        // SAFETY: every engine lies where its open placed it, the value of a `Shared`, and its
        // place stands while `self` is borrowed.
        unsafe { Shared::retain_live(NonNull::from(self)) }.map(EngineHold)
    }
}
