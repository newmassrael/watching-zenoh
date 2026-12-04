// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! FFI-boundary safety helpers shared across the exported symbols.
//!
//! Two invariants every `#[no_mangle] extern "C"` export upholds:
//!
//! 1. **No unwinding across the boundary.** A panic aborts at the C boundary in
//!    every build: without `std` the panic handler stops the program, and with it
//!    a panic reaching an `extern "C"` frame aborts there. [`guarded`] is a plain
//!    call of the body, so no export carries a landing pad.
//!
//! 2. **Raw C pointers can be moved across threads.** The wz drive loop runs
//!    on a worker thread; a subscriber's C `context` pointer must travel with
//!    it. [`SendPtr`] is the explicit, auditable assertion that the C side
//!    owns that pointer's thread-safety (the pico closure contract: the
//!    callback fires from the read task, the `drop` from teardown — never
//!    concurrently).

use wz_platform::os::{Condvar, Mutex};

// The guard and the thread-crossing pointer are compiled by every library of the ABI for itself.
mod boundary;
pub(crate) use boundary::{catch, guard_val, guarded, SendPtr};

/// A pico closure `{ context, call, drop }` adopted from the C side, generic
/// over the plane's `call` signature.
///
/// pico's closure families (`sample`, `query`, and the `reply` a later round
/// adds) are the SAME struct modulo the callback type, and share one lifecycle
/// rule: `drop(context)` runs exactly once, at teardown, never concurrently
/// with `call`. That rule is the whole mechanism, so it lives here once — a
/// second hand-written copy is a second place for the drop-once discipline to
/// drift.
///
/// **`Sync` is deliberately NOT implemented here.** Each plane must write its
/// own `unsafe impl Sync for CClosure<ItsCallbackType>`, because the safety
/// argument is per-plane and genuinely different: the subscriber plane's rests
/// on where a publish may go and the queryable plane's on where a queryable
/// admits a query from, in each arm of pico's local switches. A blanket
/// `unsafe impl<C> Sync for CClosure<C>` would silently hand that guarantee to
/// the next plane before anyone had made its argument — which is exactly the
/// class of bug R311y288 fixed on the publish plane. Rust allows `unsafe impl`
/// on a concrete instantiation, so per-plane proofs cost nothing.
///
/// `C` is the plane's pico callback typedef, which is itself already an
/// `Option<unsafe extern "C" fn(..)>` (a nullable C function pointer), so it is
/// held directly rather than re-wrapped.
pub(crate) struct CClosure<C> {
    pub(crate) context: SendPtr,
    pub(crate) call: C,
    pub(crate) drop: Option<unsafe extern "C" fn(*mut core::ffi::c_void)>,
    /// The owner it is counted in, none while it is counted in none ([`CClosure::uncounted`],
    /// [`CClosure::count_in`]): told when its `drop(context)` has run, which takes no memory of
    /// its own. Let go of by [`release`] alone, so the drop of a closure is that one call and
    /// holds no test of its own of whether the hold is there.
    released: core::mem::ManuallyDrop<Option<HeldIn>>,
}

/// The owner a closure is counted in: the count of the closures it answers for, which lies in the
/// owner's place, and how that place is given back. The place goes back once its owner has let go
/// of it ([`OpenClosures::retire`]) and no closure counted in it is held, by whichever of the two
/// comes last, so a closure let go of after its owner (an undeclare or a close made from inside the
/// closure's own callback, which cannot wait for it) still finds its count, and nothing is
/// allocated for any closure.
#[derive(Clone, Copy)]
pub(crate) struct CountIn {
    open: core::ptr::NonNull<OpenClosures>,
    place: core::ptr::NonNull<core::ffi::c_void>,
    give_back: unsafe fn(core::ptr::NonNull<core::ffi::c_void>),
}

// SAFETY: the count it names is a lock, and the place is given back once, by the one thread the
// count tells it is last (`CountIn::new`); a closure is dropped on whatever thread lets go of it.
unsafe impl Send for CountIn {}
// SAFETY: as `Send`: a shared `CountIn` reads nothing but through the count's lock.
unsafe impl Sync for CountIn {}

impl CountIn {
    /// The owner whose closures `open` counts, its place `place`, given back by
    /// `give_back(place)`.
    ///
    /// # Safety
    /// `open` lies in `place` and stands until `give_back(place)` runs. The owner calls
    /// [`OpenClosures::retire`] once and, when it answers `true`, gives the place back itself;
    /// otherwise the place is the last closure's to give back, and nothing else gives it back.
    pub(crate) unsafe fn new(
        open: &OpenClosures,
        place: core::ptr::NonNull<core::ffi::c_void>,
        give_back: unsafe fn(core::ptr::NonNull<core::ffi::c_void>),
    ) -> Self {
        Self {
            open: core::ptr::NonNull::from(open),
            place,
            give_back,
        }
    }

    /// The count, which stands while a closure counted in it is held (`Self::new`).
    fn open(&self) -> &OpenClosures {
        // SAFETY: the count stands until the place is given back, which waits for this closure.
        unsafe { self.open.as_ref() }
    }

    /// Hold one open in this owner until the hold is dropped: a closure's, or a background
    /// entity's place, which the owner's close waits for as it waits for a closure.
    pub(crate) fn hold(self) -> HeldIn {
        self.open().count_one(false);
        HeldIn(self)
    }

    /// Keep the owner's place until the hold is dropped, for what lies in it and is reached apart
    /// from the owner after it let go: the place stands, and the owner's close does not wait for
    /// it, as it is no closure.
    #[cfg(any(
        feature = "advanced",
        all(
            test,
            not(feature = "engine-tokio"),
            feature = "peer",
            feature = "query"
        )
    ))]
    pub(crate) fn keep(self) -> KeptIn {
        self.open().count_one(true);
        KeptIn(self)
    }

    /// Whether the owner still holds its place, for a keep that reads what lies there only while
    /// the owner does: `false` once the owner let go of it.
    #[cfg(feature = "advanced")]
    pub(crate) fn owner_holds(&self) -> bool {
        self.open().owner_holds()
    }

    /// One hold, or one keep (`kept`), let go of: the last of them let go of after the owner let
    /// go of its place gives the place back. One body for both, out of line, as every drop of a
    /// hold or a keep reaches it.
    #[inline(never)]
    fn let_go(&self, kept: bool) {
        if self.open().uncount_one(kept) {
            // SAFETY: the owner let go of its place and this was the last hold or keep counted in
            // it, so the place is this call's to give back, once (`CountIn::new`).
            unsafe { (self.give_back)(self.place) };
        }
    }
}

/// One keep of an owner's place ([`CountIn::keep`]): dropped, it tells the count, and the last of
/// the holds and keeps let go of after the owner let go of its place gives the place back.
#[cfg(any(
    feature = "advanced",
    all(
        test,
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "query"
    )
))]
pub(crate) struct KeptIn(CountIn);

#[cfg(any(
    feature = "advanced",
    all(
        test,
        not(feature = "engine-tokio"),
        feature = "peer",
        feature = "query"
    )
))]
impl Drop for KeptIn {
    fn drop(&mut self) {
        self.0.let_go(true);
    }
}

#[cfg(feature = "advanced")]
impl KeptIn {
    /// The place this keep is counted in, the keep left counted: what lets it go is kept apart
    /// from this value, by one pointer ([`Self::adopt`] takes it back), as a hold's is
    /// ([`HeldIn::into_place`]).
    pub(crate) fn into_place(self) -> core::ptr::NonNull<core::ffi::c_void> {
        let place = self.0.place;
        core::mem::forget(self);
        place
    }

    /// A keep of `count` parted from its value by [`Self::into_place`], taken back to be let go
    /// of.
    ///
    /// # Safety
    /// `count` is the count a keep parted by [`Self::into_place`] was counted in, and that keep
    /// is taken back once, here.
    pub(crate) unsafe fn adopt(count: CountIn) -> Self {
        Self(count)
    }
}

/// One held open in an owner's count ([`CountIn::hold`]): dropped, it tells the count, and the
/// last one let go of after the owner let go of its place gives the place back.
pub(crate) struct HeldIn(CountIn);

impl HeldIn {
    /// The place this hold is counted in, the hold left counted: what lets it go is kept apart
    /// from this value, by one pointer ([`Self::adopt`] takes it back).
    pub(crate) fn into_place(self) -> core::ptr::NonNull<core::ffi::c_void> {
        let place = self.0.place;
        core::mem::forget(self);
        place
    }

    /// A hold of `count` parted from its value by [`Self::into_place`], taken back to be let go
    /// of.
    ///
    /// # Safety
    /// `count` is the count a hold parted by [`Self::into_place`] was counted in, and that hold
    /// is taken back once, here.
    pub(crate) unsafe fn adopt(count: CountIn) -> Self {
        Self(count)
    }
}

impl Drop for HeldIn {
    fn drop(&mut self) {
        self.0.let_go(false);
    }
}

impl<C> CClosure<C> {
    /// Adopt a moved C closure's fields. The caller nulls the source (pico's
    /// consume-on-all-paths contract): from here this value owns the
    /// responsibility to run `drop(context)`. Counted in no owner until [`Self::count_in`], so a
    /// closure dropped before it (a call refused before its session is read) runs its
    /// `drop(context)` and tells nobody.
    pub(crate) fn uncounted(
        context: *mut core::ffi::c_void,
        call: C,
        drop: Option<unsafe extern "C" fn(*mut core::ffi::c_void)>,
    ) -> Self {
        Self {
            context: SendPtr(context),
            call,
            drop,
            released: core::mem::ManuallyDrop::new(None),
        }
    }

    /// The closure's context, C function and C drop, for a holder that runs the drop itself (an
    /// engine's row, `wz_capi_port::SubscriberSink::c`): this value no longer drops it. Taken
    /// from a closure counted in no owner, as that holder tells none.
    pub(crate) fn into_c_parts(
        self,
    ) -> (
        *mut core::ffi::c_void,
        C,
        Option<unsafe extern "C" fn(*mut core::ffi::c_void)>,
    )
    where
        C: Copy,
    {
        let mut this = core::mem::ManuallyDrop::new(self);
        debug_assert!(
            this.released.is_none(),
            "a closure handed to a row is counted in no owner"
        );
        (this.context.0, this.call, this.drop.take())
    }

    /// Count this closure in `owner` until its `drop(context)` has run, so the owner waits for it
    /// ([`OpenClosures::wait_none`]) and its place stands until then. A closure counted already
    /// is left as it is.
    #[cfg(any(
        feature = "query",
        feature = "connectivity",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        test
    ))]
    pub(crate) fn count_in(&mut self, owner: CountIn) {
        if self.released.is_none() {
            *self.released = Some(owner.hold());
        }
    }
}

impl<C> Drop for CClosure<C> {
    fn drop(&mut self) {
        release(self.context, &mut self.drop, &mut self.released);
    }
}

/// Let a closure go: the program's `drop(context)`, once, and then the closure's hold of its
/// owner, which may give the owner's place back. Nothing in it depends on the callback's type, so
/// a build with many closure kinds and many places a closure goes (the advanced feature's and the
/// connectivity events') has it as one body out of line for every closure, where each closure
/// type's drop, inlined at each place, held a copy of it. A build with a few kinds keeps it the
/// drop's own body: there a call and its arguments at each place cost more than the copies.
#[cfg_attr(any(feature = "advanced", feature = "connectivity"), inline(never))]
#[cfg_attr(
    not(any(feature = "advanced", feature = "connectivity")),
    inline(always)
)]
fn release(
    context: SendPtr,
    program_drop: &mut Option<unsafe extern "C" fn(*mut core::ffi::c_void)>,
    released: &mut Option<HeldIn>,
) {
    if let Some(dropfn) = program_drop.take() {
        // SAFETY: pico contract — drop runs once, never concurrently with
        // call.
        let ctx = context.0;
        let _ = catch(|| unsafe {
            dropfn(ctx);
        });
    }
    // The hold is let go of after the drop above has run, and may give back the place the
    // count lies in.
    drop(released.take());
}

/// How many closures an owner answers for are still held: counted up as each is adopted under the
/// owner ([`CClosure::count_in`]) and down as each runs its `drop(context)`, so the owner waits
/// until none is open, as zenoh-pico's close waits for the callbacks in flight
/// (`_z_sync_group_wait`), with no latch and no allocation for each closure. It lies inline in
/// the owner's place, which stands until the owner has let go of it and no closure is held
/// (`CountIn`), so a closure let go of after its owner stopped waiting (a close made from
/// inside a callback) still has its count to tell.
///
/// Its lock and condition variable are a kernel's in a Zephyr image, which are made where they
/// stay and never moved (`Self::init_at`); only a build whose lock is the host's makes one by
/// value.
#[cfg_attr(any(test, feature = "engine-tokio"), derive(Default))]
pub(crate) struct OpenClosures {
    state: Mutex<Open>,
    none_open: Condvar,
}

/// The closures an owner's count holds, the keeps of its place ([`KeptIn`]), and whether the
/// owner has let go of its place.
#[derive(Default)]
struct Open {
    held: usize,
    kept: usize,
    retired: bool,
}

impl Open {
    /// Nothing holds or keeps the place.
    fn unheld(&self) -> bool {
        self.held == 0 && self.kept == 0
    }
}

impl OpenClosures {
    /// A count with no closure held, made in `at` with its lock and condition variable made where
    /// they stay.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The count is not moved from `at` until it is dropped there.
    // Built where a caller is: the cooperative engine's session tail, the answering places of
    // `object_slot` (`write_at`, `write_parts`) and this module's tests. A tokio-engine build
    // with none of those features makes no count in place.
    #[cfg(any(
        test,
        not(feature = "engine-tokio"),
        feature = "query",
        feature = "connectivity",
        feature = "advanced",
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(crate) unsafe fn init_at(at: core::ptr::NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!((*at).state)),
                |open| open.write(Open::default()),
            );
            wz_platform::os::condvar_in(core::ptr::NonNull::new_unchecked(
                core::ptr::addr_of_mut!((*at).none_open),
            ));
        }
    }

    /// One more held open here, or one more keep of the owner's place (`kept`), which no wait
    /// waits for. The place must stand: its owner holds it, or, once the owner let go of it, a hold
    /// or a keep counted before does (a background listener's place, which the session's table of
    /// listeners holds and its fan holds again for each call). One body, out of line, as every
    /// hold and keep reaches it, as every let-go reaches `CountIn::let_go`'s.
    #[inline(never)]
    fn count_one(&self, kept: bool) {
        let mut state = self.state.lock();
        debug_assert!(
            !(state.retired && state.unheld()),
            "a closure or a keep is counted in a place already given back"
        );
        if kept {
            state.kept = state.kept.saturating_add(1);
        } else {
            state.held = state.held.saturating_add(1);
        }
    }

    /// One held, or one keep (`kept`), let go of: `true` when nothing else holds or keeps the
    /// place and the owner has let go of it, which the caller then gives back.
    fn uncount_one(&self, kept: bool) -> bool {
        let mut state = self.state.lock();
        if kept {
            state.kept = state.kept.saturating_sub(1);
        } else {
            state.held = state.held.saturating_sub(1);
            // Every close is told, as a waiter may wait for fewer held rather than none
            // ([`Self::wait_at_most`]).
            self.none_open.notify_all();
        }
        state.unheld() && state.retired
    }

    /// Whether the owner still holds its place: `false` once it let go of it ([`Self::retire`]).
    #[cfg(feature = "advanced")]
    fn owner_holds(&self) -> bool {
        !self.state.lock().retired
    }

    /// The owner lets go of its place: `true` when no closure counted here is held and no keep
    /// ([`KeptIn`]) is, so the owner gives the place back now; otherwise the last of them gives it
    /// back.
    pub(crate) fn retire(&self) -> bool {
        let mut state = self.state.lock();
        debug_assert!(!state.retired, "an owner lets go of its place once");
        state.retired = true;
        state.unheld()
    }

    /// Block until no closure counted here is held, unless this thread is inside one of the
    /// program's callbacks: that callback holds a closure, so waiting would wait for itself; the
    /// closure is then released when the callback returns.
    pub(crate) fn wait_none(&self) {
        self.wait_at_most(0);
    }

    /// Block until at most `kept` are held here: the holds the caller has itself and lets go of
    /// after, so it waits for every other one, closures among them, and not for its own. Returns
    /// at once inside one of the program's callbacks, as [`Self::wait_none`] does.
    pub(crate) fn wait_at_most(&self, kept: usize) {
        if InCallback::here() {
            return;
        }
        let mut state = self.state.lock();
        while state.held > kept {
            state = self.none_open.wait(state);
        }
    }
}

/// The program's callbacks, run with the calling thread marked as inside one for as long as each
/// runs: a door of the core that waits for the program's callbacks (an undeclare, a close) returns
/// without waiting where the wait would be for the callback that is waiting. Every thread is
/// marked, however many run callbacks at once, so no callback is refused for want of room.
pub(crate) struct InCallback;

impl InCallback {
    /// Run `call` as one of the program's callbacks on the calling thread, marked until it
    /// returns or unwinds; nested calls keep the mark of the outermost.
    // Out of line: every site that calls the program would otherwise hold its own copy of the mark.
    #[inline(never)]
    pub(crate) fn run(call: &mut dyn FnMut()) {
        callback_depth::within(call);
    }

    /// Whether the calling thread is inside one of the program's callbacks.
    pub(crate) fn here() -> bool {
        callback_depth::here()
    }
}

/// How many of the program's callbacks the library did not run: none in every build, as every
/// form of the mark of the threads inside callbacks holds any number of them (a thread-local, a
/// link in the thread's own frame, or one count where one thread calls the library), so a refusal
/// is structurally absent. The door stays for the programs that read it.
#[cfg(feature = "callbacks-refused")]
#[no_mangle]
pub extern "C" fn zext_callbacks_get_refused() -> usize {
    0
}

/// How many of the program's callbacks each thread is running: a thread-local count in the tokio
/// engine's build, which links `std`.
#[cfg(feature = "engine-tokio")]
mod callback_depth {
    use core::cell::Cell;

    std::thread_local! {
        static IN_CALLBACK: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn within(call: &mut dyn FnMut()) {
        IN_CALLBACK.with(|depth| depth.set(depth.get().saturating_add(1)));
        let _entered = Entered;
        call();
    }

    pub(super) fn here() -> bool {
        IN_CALLBACK.with(|depth| depth.get()) > 0
    }

    /// One callback of the calling thread, counted out as it drops, so one that unwinds is too.
    struct Entered;

    impl Drop for Entered {
        fn drop(&mut self) {
            // This callback was counted in, so the count is one or more.
            IN_CALLBACK.with(|depth| depth.set(depth.get().saturating_sub(1)));
        }
    }
}

/// The threads inside the program's callbacks in a library without `std` and with threads: a set
/// each thread is in for as long as its outermost callback runs, by its word while it is the only
/// one and by a link in its own frame beside it, since an MCU kernel gives a Rust image no
/// thread-local storage and a session takes no heap after it opens.
#[cfg(all(not(feature = "engine-tokio"), feature = "multi-thread"))]
mod callback_depth {
    use wz_platform::os::ThreadSet;

    static IN_CALLBACK: ThreadSet = ThreadSet::new();

    pub(super) fn within(call: &mut dyn FnMut()) {
        IN_CALLBACK.within(call);
    }

    pub(super) fn here() -> bool {
        IN_CALLBACK.holds_current()
    }
}

/// How deep the one thread that calls the library is inside the program's callbacks, in the
/// single-threaded arm: the program calls from one thread at a time, as zenoh-pico's arm without
/// threads asks, and no task of the library's runs a callback, so one count is every thread's.
/// Read and written in two steps, with no read-modify-write a target without one would lack.
#[cfg(all(not(feature = "engine-tokio"), not(feature = "multi-thread")))]
mod callback_depth {
    use core::sync::atomic::{AtomicUsize, Ordering};

    static DEPTH: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn within(call: &mut dyn FnMut()) {
        DEPTH.store(
            DEPTH.load(Ordering::Relaxed).saturating_add(1),
            Ordering::Relaxed,
        );
        let _entered = Entered;
        call();
    }

    pub(super) fn here() -> bool {
        DEPTH.load(Ordering::Relaxed) > 0
    }

    /// One callback of the thread, counted out as it drops, so one that unwinds is too.
    struct Entered;

    impl Drop for Entered {
        fn drop(&mut self) {
            DEPTH.store(
                DEPTH.load(Ordering::Relaxed).saturating_sub(1),
                Ordering::Relaxed,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::InCallback;

    /// A callback marks its own thread, nested callbacks keep the mark of the outermost, and the
    /// mark ends with it; another thread is in no callback. Turned red by a mark ended by a nested
    /// callback, or a mark another thread reads.
    #[test]
    fn a_callback_marks_its_thread_until_the_outermost_returns() {
        assert!(!InCallback::here());
        InCallback::run(&mut || {
            assert!(InCallback::here(), "the callback is marked");
            InCallback::run(&mut || assert!(InCallback::here(), "and a nested one"));
            assert!(InCallback::here(), "the outer callback still runs");
            #[cfg(any(feature = "engine-tokio", feature = "multi-thread"))]
            {
                let elsewhere = std::thread::spawn(InCallback::here)
                    .join()
                    .expect("the probe thread ends");
                assert!(!elsewhere, "another thread is in no callback");
            }
        });
        assert!(!InCallback::here(), "the mark ends with the callback");
    }

    /// A callback that unwinds ends its mark all the same. Turned red by a mark counted out only
    /// on a normal return.
    #[test]
    fn a_callback_that_unwinds_ends_its_mark() {
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            InCallback::run(&mut || panic!("a callback that unwinds"));
        }));
        assert!(unwound.is_err(), "CONTROL: the callback unwound");
        assert!(!InCallback::here());
    }

    /// More threads inside callbacks at once than the build's `CALLBACK_THREADS` states are each
    /// marked on their own, and the door that counts refused callbacks answers none. Turned red by
    /// a mark of fixed room, which refuses or misses the thread past it.
    #[cfg(any(feature = "engine-tokio", feature = "multi-thread"))]
    #[test]
    fn more_threads_than_callback_threads_are_each_marked_and_none_refused() {
        let threads = wz_session_core::caps::CALLBACK_THREADS + 2;
        let inside = std::sync::Barrier::new(threads);
        let marked = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                let (inside, marked) = (&inside, &marked);
                scope.spawn(move || {
                    InCallback::run(&mut || {
                        inside.wait();
                        if InCallback::here() {
                            marked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        inside.wait();
                    });
                    assert!(!InCallback::here(), "each mark ends with its callback");
                });
            }
        });
        assert_eq!(
            marked.load(std::sync::atomic::Ordering::Relaxed),
            threads,
            "every thread ran its callback marked"
        );
        #[cfg(feature = "callbacks-refused")]
        assert_eq!(super::zext_callbacks_get_refused(), 0);
    }
}

#[cfg(test)]
mod closure_tests {
    //! A closure counted in an owner is open there from its count to its drop, and the owner's
    //! place goes back with the last of the owner and its closures.
    use super::*;
    use core::ptr::NonNull;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// The C drop the closures of these tests run: counts how often it ran.
    unsafe extern "C" fn counted_drop(context: *mut core::ffi::c_void) {
        // SAFETY: each test hands the address of its own counter, which outlives the closure.
        unsafe { (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }

    type Closure = CClosure<Option<unsafe extern "C" fn()>>;

    fn closure(dropped: &AtomicUsize) -> Closure {
        Closure::uncounted(
            core::ptr::from_ref(dropped).cast_mut().cast(),
            None,
            Some(counted_drop),
        )
    }

    /// An owner's place: its count, and how often the place was given back.
    #[derive(Default)]
    struct Owner {
        open: OpenClosures,
        given_back: AtomicUsize,
    }

    /// Give an [`Owner`]'s place back: count it.
    unsafe fn give_back_owner(place: NonNull<core::ffi::c_void>) {
        // SAFETY: every place of these tests is an `Owner` that outlives its closures.
        unsafe { place.cast::<Owner>().as_ref() }
            .given_back
            .fetch_add(1, Ordering::SeqCst);
    }

    fn owner_of(owner: &Owner) -> CountIn {
        // SAFETY: the owner outlives every closure of the test, and no test gives its place back
        // other than as the count tells.
        unsafe { CountIn::new(&owner.open, NonNull::from(owner).cast(), give_back_owner) }
    }

    fn held(owner: &Owner) -> usize {
        owner.open.state.lock().held
    }

    /// A count made where it stays (`OpenClosures::init_at`), as a kernel's lock must be, starts
    /// with nothing held, kept or retired, and counts as one made by value does: a closure counted
    /// holds it, its release lets it go with the owner still holding the place, and the owner's
    /// retire then gives the place back at once. Turned red by an `init_at` that leaves the count
    /// anything but empty.
    #[test]
    fn a_count_made_in_its_place_starts_empty_and_counts() {
        let mut place = core::mem::MaybeUninit::<OpenClosures>::uninit();
        // SAFETY: `place` is valid for one count, aligned and holding none, and it is not moved
        // until the count is dropped in it below.
        let open = unsafe {
            OpenClosures::init_at(NonNull::from(&mut place).cast());
            place.assume_init_ref()
        };
        assert_eq!(open.state.lock().held, 0, "nothing is held at first");
        assert_eq!(open.state.lock().kept, 0, "nothing is kept at first");
        open.count_one(false);
        assert_eq!(open.state.lock().held, 1);
        assert!(
            !open.uncount_one(false),
            "CONTROL: the owner still holds its place"
        );
        open.wait_none();
        assert!(open.retire(), "an empty count's owner gives its place back");
        // SAFETY: the count was made in `place` and nothing borrows it past here.
        unsafe { place.assume_init_drop() };
    }

    /// An owner's count is open while a closure counted in it is held and none once its drop ran;
    /// a closure counted twice counts once, and one counted in no owner tells none.
    #[test]
    fn a_counted_closure_is_open_until_its_drop_ran() {
        let dropped = AtomicUsize::new(0);
        let owner = Owner::default();
        let mut first = closure(&dropped);
        first.count_in(owner_of(&owner));
        first.count_in(owner_of(&owner));
        let mut second = closure(&dropped);
        second.count_in(owner_of(&owner));
        assert_eq!(held(&owner), 2, "each closure counts once");
        drop(closure(&dropped));
        assert_eq!(held(&owner), 2, "a closure counted nowhere tells no owner");
        drop(first);
        drop(second);
        assert_eq!(held(&owner), 0);
        owner.open.wait_none();
        assert_eq!(dropped.load(Ordering::SeqCst), 3, "every drop ran");
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            0,
            "an owner still held keeps its place"
        );
    }

    /// An owner that lets go of its place while closures are held leaves the place to the last of
    /// them, which gives it back once.
    #[test]
    fn the_last_closure_gives_back_the_place_its_owner_let_go_of() {
        let dropped = AtomicUsize::new(0);
        let owner = Owner::default();
        let mut first = closure(&dropped);
        first.count_in(owner_of(&owner));
        let mut second = closure(&dropped);
        second.count_in(owner_of(&owner));
        assert!(!owner.open.retire(), "two closures are held");
        drop(first);
        assert_eq!(owner.given_back.load(Ordering::SeqCst), 0, "one still held");
        drop(second);
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            1,
            "the last closure gave the place back"
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 2);
    }

    /// An owner that lets go of its place with no closure held gives it back itself: no closure
    /// let go of before does.
    #[test]
    fn an_owner_with_no_closure_held_gives_its_place_back_itself() {
        let dropped = AtomicUsize::new(0);
        let owner = Owner::default();
        let mut only = closure(&dropped);
        only.count_in(owner_of(&owner));
        drop(only);
        assert!(owner.open.retire(), "none is held");
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            0,
            "the closure, let go of before its owner, gave nothing back"
        );
    }

    /// A wait returns once the last closure counted is let go of on another thread.
    #[test]
    fn a_wait_returns_when_the_last_closure_goes() {
        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        let owner = std::sync::Arc::new(Owner::default());
        let mut held_closure = closure(&DROPPED);
        held_closure.count_in(owner_of(&owner));
        let kept = std::sync::Arc::clone(&owner);
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(held_closure);
            drop(kept);
        });
        owner.open.wait_none();
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            1,
            "the wait outlasted the drop"
        );
        release.join().expect("the releasing thread ends");
    }

    /// A wait for all but the waiter's own hold returns once the other closure is let go of on
    /// another thread, and leaves that hold counted. Turned red by a close that tells a waiter
    /// only when none is held, which leaves this wait waiting on its own hold.
    #[test]
    fn a_wait_for_all_but_its_own_hold_returns_when_the_others_go() {
        static DROPPED: AtomicUsize = AtomicUsize::new(0);
        let owner = std::sync::Arc::new(Owner::default());
        let own = owner_of(&owner).hold();
        let mut other = closure(&DROPPED);
        other.count_in(owner_of(&owner));
        assert_eq!(held(&owner), 2);
        let kept = std::sync::Arc::clone(&owner);
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(other);
            drop(kept);
        });
        owner.open.wait_at_most(1);
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            1,
            "the wait outlasted the other closure's drop"
        );
        assert_eq!(held(&owner), 1, "the waiter's own hold is still counted");
        release.join().expect("the releasing thread ends");
        drop(own);
        assert_eq!(held(&owner), 0);
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            0,
            "an owner still held keeps its place"
        );
    }

    /// What the program's drop of [`watched_drop`] reads of its owner: how many closures the
    /// owner held while the drop ran.
    struct Watch {
        owner: *const Owner,
        held_at_drop: AtomicUsize,
    }

    /// A C drop that records how many closures its owner held while it ran.
    unsafe extern "C" fn watched_drop(context: *mut core::ffi::c_void) {
        // SAFETY: the test hands the address of its `Watch`, which outlives the closure, and the
        // owner the watch names, which outlives it too.
        let watch = unsafe { &*context.cast::<Watch>() };
        // SAFETY: as above.
        let owner = unsafe { &*watch.owner };
        watch.held_at_drop.store(held(owner), Ordering::SeqCst);
    }

    /// A closure lets go of its hold of its owner when it goes, one the program gave no drop as
    /// well, and only after the program's drop has run, which finds the closure still counted.
    /// Turned red by a release that returns before the hold when there is no program drop, or
    /// that lets the hold go before the program's drop.
    #[test]
    fn a_closure_lets_its_hold_go_after_its_drop_and_with_none() {
        let owner = Owner::default();
        let mut bare = Closure::uncounted(core::ptr::null_mut(), None, None);
        bare.count_in(owner_of(&owner));
        assert_eq!(held(&owner), 1);
        drop(bare);
        assert_eq!(held(&owner), 0, "a closure with no drop lets its hold go");

        let watch = Watch {
            owner: &owner,
            held_at_drop: AtomicUsize::new(usize::MAX),
        };
        let mut watched = Closure::uncounted(
            core::ptr::from_ref(&watch).cast_mut().cast(),
            None,
            Some(watched_drop),
        );
        watched.count_in(owner_of(&owner));
        drop(watched);
        assert_eq!(
            watch.held_at_drop.load(Ordering::SeqCst),
            1,
            "the program's drop ran while the closure was still counted"
        );
        assert_eq!(held(&owner), 0, "the hold went after the drop");
    }

    /// The parts a closure hands to a row are the row's to let go of: the closure runs no drop of
    /// its own once it has handed them out. Turned red by a release that runs for a closure whose
    /// parts were taken.
    #[test]
    fn a_closure_whose_parts_are_handed_out_runs_no_drop() {
        let dropped = AtomicUsize::new(0);
        let (context, _, program_drop) = closure(&dropped).into_c_parts();
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "the closure ran no drop");
        let program_drop = program_drop.expect("the drop is handed out with the parts");
        // SAFETY: the context is the counter's address, which outlives the call.
        unsafe { program_drop(context) };
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }
}
