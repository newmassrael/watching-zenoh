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

#[cfg(any(feature = "advanced", test))]
use wz_platform::os::Mutex;

// The guard and the thread-crossing pointer are compiled by every library of the ABI for itself.
mod boundary;
#[cfg(not(feature = "call-cause"))]
pub(crate) use boundary::{aside, guarded, step};
pub(crate) use boundary::{catch, guard_val, SendPtr};

/// Run an export body that returns a status code, its failure told to the calling thread's record
/// of why a call failed.
#[cfg(feature = "call-cause")]
#[inline(always)]
pub(crate) fn guarded(body: impl FnOnce() -> crate::result::ZResult) -> crate::result::ZResult {
    crate::call_cause::answered(boundary::guarded(body))
}

/// Call an export as a step of another call, whose refusal is the thread's failure where the step's
/// ends it.
#[cfg(feature = "call-cause")]
#[inline(always)]
pub(crate) fn step(call: impl FnOnce() -> crate::result::ZResult) -> crate::result::ZResult {
    crate::call_cause::step(|| boundary::step(call))
}

/// Call an export whose answer is not the program's: its failure is not the thread's.
#[cfg(feature = "call-cause")]
#[inline(always)]
pub(crate) fn aside(call: impl FnOnce() -> crate::result::ZResult) -> crate::result::ZResult {
    crate::call_cause::aside(|| boundary::aside(call))
}

/// Write `size` to `out` (rule E4): `Z_OK`; `Z_ERR_NULL` for a null `out`;
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` for no size, a size past the address space, `out` then 0.
///
/// # Safety
/// `out` is null or writable.
#[cfg(any(
    feature = "advanced-lent-storage",
    feature = "app-transport",
    feature = "entropy-source",
    feature = "time-base"
))]
pub(crate) unsafe fn size_into(out: *mut usize, size: Option<usize>) -> crate::result::ZResult {
    if out.is_null() {
        return crate::result::Z_ERR_NULL;
    }
    let (value, code) = size.map_or((0, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY), |size| {
        (size, crate::result::Z_OK)
    });
    // SAFETY: the caller's.
    unsafe { out.write(value) };
    code
}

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
}

/// The owner a hold or a keep is counted in: the count, which lies in the owner's place, and how
/// that place is given back. The place goes back once its owner has let go of it
/// ([`OpenClosures::retire`]) and nothing counted in it is left, by whichever of the two comes
/// last, so what is let go of after its owner (an undeclare or a close made from inside the
/// callback of a closure the place keeps, which cannot wait for it) still finds its count, and
/// nothing is allocated for any hold.
#[cfg(any(feature = "advanced", test))]
#[derive(Clone, Copy)]
pub(crate) struct CountIn {
    open: core::ptr::NonNull<OpenClosures>,
    place: core::ptr::NonNull<core::ffi::c_void>,
    give_back: unsafe fn(core::ptr::NonNull<core::ffi::c_void>),
}

// SAFETY: the count it names is a lock, and the place is given back once, by the one thread the
// count tells it is last (`CountIn::new`); a hold is dropped on whatever thread lets go of it.
#[cfg(any(feature = "advanced", test))]
unsafe impl Send for CountIn {}
// SAFETY: as `Send`: a shared `CountIn` reads nothing but through the count's lock.
#[cfg(any(feature = "advanced", test))]
unsafe impl Sync for CountIn {}

#[cfg(any(feature = "advanced", test))]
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
    #[cfg(feature = "advanced")]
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
#[cfg(feature = "advanced")]
pub(crate) struct KeptIn(CountIn);

#[cfg(feature = "advanced")]
impl Drop for KeptIn {
    fn drop(&mut self) {
        self.0.let_go(true);
    }
}

#[cfg(feature = "advanced")]
impl KeptIn {
    /// The place this keep is counted in, the keep left counted: what lets it go is kept apart
    /// from this value, by one pointer ([`Self::adopt`] takes it back).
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
#[cfg(any(feature = "advanced", test))]
pub(crate) struct HeldIn(CountIn);

#[cfg(any(feature = "advanced", test))]
impl Drop for HeldIn {
    fn drop(&mut self) {
        self.0.let_go(false);
    }
}

impl<C> CClosure<C> {
    /// Adopt a moved C closure's fields. The caller nulls the source (pico's
    /// consume-on-all-paths contract): from here this value owns the
    /// responsibility to run `drop(context)`. It is counted in no owner: what must stand until
    /// that drop has run is held by the closure's holder, let go of after it.
    pub(crate) fn uncounted(
        context: *mut core::ffi::c_void,
        call: C,
        drop: Option<unsafe extern "C" fn(*mut core::ffi::c_void)>,
    ) -> Self {
        Self {
            context: SendPtr(context),
            call,
            drop,
        }
    }

    /// The closure's context, C function and C drop, for a holder that runs the drop itself (an
    /// engine's row, `crate::pubsub::subscriber_sink`): this value no longer drops it.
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
        (this.context.0, this.call, this.drop.take())
    }
}

impl<C> Drop for CClosure<C> {
    fn drop(&mut self) {
        release(self.context, &mut self.drop);
    }
}

/// Let a closure go: the program's `drop(context)`, once. Nothing in it depends on the callback's
/// type, so a build with many closure kinds and many places a closure goes (the advanced feature's and the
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
) {
    if let Some(dropfn) = program_drop.take() {
        // SAFETY: pico contract — drop runs once, never concurrently with
        // call.
        let ctx = context.0;
        let _ = catch(|| unsafe {
            dropfn(ctx);
        });
    }
}

/// How many holds and keeps of an owner's place are left: counted up as each is taken
/// ([`CountIn::hold`], `CountIn::keep`) and down as each is let go of, so the owner's place goes
/// back with the last of the owner and them, with no latch and no allocation for each. It lies
/// inline in the owner's place. Nothing waits on it: the wait for the calls in
/// flight and their drops, zenoh-pico's `_z_sync_group_wait`, is the engine's one join, made by
/// the undeclaration or the close the owner asks of it.
///
/// Its lock is a kernel's in a Zephyr image, which is made where it stays and never moved
/// (`Self::init_at`); only a build whose lock is the host's makes one by value.
#[cfg(any(feature = "advanced", test))]
#[cfg_attr(test, derive(Default))]
pub(crate) struct OpenClosures {
    state: Mutex<Open>,
}

/// The holds of an owner's place, the keeps of it (`KeptIn`), and whether the owner has let go of
/// it.
#[cfg(any(feature = "advanced", test))]
#[derive(Default)]
struct Open {
    held: usize,
    kept: usize,
    retired: bool,
}

#[cfg(any(feature = "advanced", test))]
impl Open {
    /// Nothing holds or keeps the place.
    fn unheld(&self) -> bool {
        self.held == 0 && self.kept == 0
    }
}

#[cfg(any(feature = "advanced", test))]
impl OpenClosures {
    /// A count with nothing held, made in `at` with its lock made where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The count is not moved from `at` until it is dropped there.
    pub(crate) unsafe fn init_at(at: core::ptr::NonNull<Self>) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            wz_platform::os::mutex_in(
                core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!((*at).state)),
                |open| open.write(Open::default()),
            );
        }
    }

    /// One more held open here, or one more keep of the owner's place (`kept`). The place must
    /// stand: its owner holds it, or, once the owner let go of it, a hold or a keep counted before
    /// does. One body, out of line, as every hold and keep reaches it, as every let-go reaches
    /// `CountIn::let_go`'s.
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
        }
        state.unheld() && state.retired
    }

    /// Whether the owner still holds its place: `false` once it let go of it ([`Self::retire`]).
    #[cfg(feature = "advanced")]
    fn owner_holds(&self) -> bool {
        !self.state.lock().retired
    }

    /// The owner lets go of its place: `true` when no hold and no keep (`KeptIn`) counted here is
    /// left, so the owner gives the place back now; otherwise the last of them gives it back.
    pub(crate) fn retire(&self) -> bool {
        let mut state = self.state.lock();
        debug_assert!(!state.retired, "an owner lets go of its place once");
        state.retired = true;
        state.unheld()
    }
}

#[cfg(test)]
std::thread_local! {
    /// The marks [`InCallback::run`] made on this thread.
    static MARKS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The program's callbacks, run with the calling thread marked as inside one for as long as each
/// runs where a question that names no session asks it of the thread: the supervision hook's
/// replacement from inside a hook, the one asker, so a build without the supervisor marks none. A
/// wait on a session's own calls asks that session instead (`wz_capi_port::EngineDeliveries`).
/// Every thread is marked, however many run callbacks at once, so no callback is refused for want
/// of room.
pub(crate) struct InCallback;

impl InCallback {
    /// Run `call` as one of the program's callbacks on the calling thread, marked until it
    /// returns or unwinds; nested calls keep the mark of the outermost.
    // Each site's closure is handed on as a thin callback: one body in the image, with no second
    // copy behind a vtable's `call_once`.
    #[inline(always)]
    pub(crate) fn run(#[allow(unused_mut)] mut call: impl FnMut()) {
        #[cfg(feature = "call-cause")]
        let call = || wz_session_core::write_failure::in_callback(&mut call);
        Self::mark(call);
    }

    /// Run `call` inside the mark.
    #[inline(always)]
    fn mark(mut call: impl FnMut()) {
        #[cfg(feature = "supervision")]
        Self::run_thin(wz_session_core::thin_call::Step::new(&mut call));
        #[cfg(not(feature = "supervision"))]
        {
            #[cfg(test)]
            MARKS.with(|marks| marks.set(marks.get().wrapping_add(1)));
            call();
        }
    }

    // Out of line: every site that calls the program would otherwise hold its own copy of the mark.
    #[cfg(feature = "supervision")]
    #[inline(never)]
    fn run_thin(call: wz_session_core::thin_call::Step<'_>) {
        #[cfg(test)]
        MARKS.with(|marks| marks.set(marks.get().wrapping_add(1)));
        callback_depth::within(call);
    }

    /// How often the calling thread was marked inside one of the program's callbacks: what a test
    /// of a stretch marked once counts.
    #[cfg(test)]
    pub(crate) fn marks() -> usize {
        MARKS.with(core::cell::Cell::get)
    }

    /// Call the program's C function `call` with `argument`, the plane's lent value, and
    /// `context`, as one of the program's callbacks: every plane whose port erased its callback
    /// hands its value through this one body, so no plane holds a closure and a mark of its own.
    ///
    /// # Safety
    /// `call` was erased from a function whose first argument `argument` points at, `context`
    /// is its closure's, the call may be made from here, now, and `argument` outlives the call.
    // A mark is a call of its own, which every site would hold a copy of. With none the site's own
    // frame, which lies under the callback, holds all there is.
    #[cfg_attr(feature = "supervision", inline(never))]
    #[cfg_attr(not(feature = "supervision"), inline(always))]
    pub(crate) unsafe fn call(
        call: wz_capi_port::CCall,
        argument: *const core::ffi::c_void,
        context: *mut core::ffi::c_void,
    ) {
        // What a thread keeps of its failures lies in a frame of its own, made only for a thread that
        // has any: this one lies under every callback.
        #[cfg(feature = "call-cause")]
        if crate::call_cause::thread_has_any() {
            // SAFETY: the caller's.
            return unsafe { Self::call_beside_failure(call, argument, context) };
        }
        // SAFETY: the caller's, inside the mark.
        Self::mark(|| unsafe { Self::call_marked(call, argument, context) });
        #[cfg(feature = "call-cause")]
        crate::call_cause::callback_left();
    }

    /// [`Self::call`] on a thread whose failures the callback must not read, which has them back once
    /// it returned.
    ///
    /// # Safety
    /// [`Self::call`]'s.
    #[cfg(feature = "call-cause")]
    #[cold]
    #[inline(never)]
    unsafe fn call_beside_failure(
        call: wz_capi_port::CCall,
        argument: *const core::ffi::c_void,
        context: *mut core::ffi::c_void,
    ) {
        if wz_session_core::write_failure::noted() {
            // SAFETY: the caller's.
            return unsafe { Self::call_inside_write(call, argument, context) };
        }
        let before = wz_session_core::write_failure::record_aside();
        // SAFETY: the caller's.
        unsafe { Self::call_before_record(call, argument, context, before) };
    }

    /// The call of [`Self::call_beside_failure`], and `before`, the thread's record, back after it.
    ///
    /// # Safety
    /// [`Self::call`]'s.
    // The last call of its caller, whose frame is gone by then: the record alone lies under the
    // callback, not what was kept over the call that took it.
    #[cfg(feature = "call-cause")]
    #[cold]
    #[inline(never)]
    unsafe fn call_before_record(
        call: wz_capi_port::CCall,
        argument: *const core::ffi::c_void,
        context: *mut core::ffi::c_void,
        before: [usize; wz_session_core::write_failure::RECORD_WORDS],
    ) {
        // SAFETY: the caller's, inside the mark.
        Self::mark(|| unsafe { Self::call_marked(call, argument, context) });
        wz_session_core::write_failure::record_back(before);
    }

    /// [`Self::call_beside_failure`] inside a write that noted a link it failed on: the note lies in
    /// a frame of its own, as few callbacks are called from one.
    ///
    /// # Safety
    /// [`Self::call`]'s.
    #[cfg(feature = "call-cause")]
    #[cold]
    #[inline(never)]
    unsafe fn call_inside_write(
        call: wz_capi_port::CCall,
        argument: *const core::ffi::c_void,
        context: *mut core::ffi::c_void,
    ) {
        let noted = wz_session_core::write_failure::set_aside();
        // SAFETY: the caller's.
        unsafe { Self::call_beside_failure(call, argument, context) };
        wz_session_core::write_failure::put_back(noted);
    }

    /// [`Self::call`] inside a mark the calling thread holds already ([`Self::run`]): what a
    /// stretch of calls marked once makes each of its calls by.
    ///
    /// # Safety
    /// [`Self::call`]'s, made inside [`Self::run`].
    #[inline(always)]
    pub(crate) unsafe fn call_marked(
        call: wz_capi_port::CCall,
        argument: *const core::ffi::c_void,
        context: *mut core::ffi::c_void,
    ) {
        // SAFETY: the caller's.
        let _ = catch(|| unsafe { call(argument, context) });
    }

    /// Whether the calling thread is inside one of the program's callbacks.
    #[cfg(feature = "supervision")]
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

// The form of the mark this build links, under one name for `InCallback`. The three forms' modules
// are named apart, so no two module declarations of the file share a name in any build.
#[cfg(all(feature = "supervision", not(feature = "multi-thread")))]
use one_thread_depth as callback_depth;
#[cfg(all(feature = "supervision", feature = "multi-thread"))]
use thread_set_depth as callback_depth;

/// The threads inside the program's callbacks in a library without `std` and with threads: a set
/// each thread is in for as long as its outermost callback runs, by its word while it is the only
/// one and by a link in its own frame beside it, since an MCU kernel gives a Rust image no
/// thread-local storage and a session takes no heap after it opens.
#[cfg(all(feature = "supervision", feature = "multi-thread"))]
mod thread_set_depth {
    use wz_platform::os::ThreadSet;

    static IN_CALLBACK: ThreadSet = ThreadSet::new();

    pub(super) fn within(mut call: wz_session_core::thin_call::Step<'_>) {
        IN_CALLBACK.within(|| call.call());
    }

    pub(super) fn here() -> bool {
        IN_CALLBACK.holds_current()
    }
}

/// How deep the one thread that calls the library is inside the program's callbacks, in the
/// single-threaded arm: the program calls from one thread at a time, as zenoh-pico's arm without
/// threads asks, and no task of the library's runs a callback, so one count is every thread's.
/// Read and written in two steps, with no read-modify-write a target without one would lack.
#[cfg(all(feature = "supervision", not(feature = "multi-thread")))]
mod one_thread_depth {
    use core::sync::atomic::{AtomicUsize, Ordering};

    static DEPTH: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn within(mut call: wz_session_core::thin_call::Step<'_>) {
        DEPTH.store(
            DEPTH.load(Ordering::Relaxed).saturating_add(1),
            Ordering::Relaxed,
        );
        let _entered = Entered;
        call.call();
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

// The mark is made where its one asker is built (`InCallback`).
#[cfg(all(test, feature = "supervision"))]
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
            #[cfg(feature = "multi-thread")]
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

    /// Ten threads inside callbacks at once are each marked on their own, and the door that counts
    /// refused callbacks answers none. Turned red by a mark that threads share, or by one of room
    /// for fewer, which refuses or misses the thread past it.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn threads_inside_callbacks_at_once_are_each_marked_and_none_refused() {
        const THREADS: usize = 10;
        let inside = std::sync::Barrier::new(THREADS);
        let marked = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..THREADS {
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
            THREADS,
            "every thread ran its callback marked"
        );
        #[cfg(feature = "callbacks-refused")]
        assert_eq!(super::zext_callbacks_get_refused(), 0);
    }
}

#[cfg(test)]
mod closure_tests {
    //! A hold counted in an owner is open there until it is let go of, and the owner's place goes
    //! back with the last of the owner and its holds; a closure runs its program's drop once.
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
        // SAFETY: every place of these tests is an `Owner` that outlives its holds.
        unsafe { place.cast::<Owner>().as_ref() }
            .given_back
            .fetch_add(1, Ordering::SeqCst);
    }

    fn owner_of(owner: &Owner) -> CountIn {
        // SAFETY: the owner outlives every hold of the test, and no test gives its place back
        // other than as the count tells.
        unsafe { CountIn::new(&owner.open, NonNull::from(owner).cast(), give_back_owner) }
    }

    fn held(owner: &Owner) -> usize {
        owner.open.state.lock().held
    }

    /// A count made where it stays (`OpenClosures::init_at`), as a kernel's lock must be, starts
    /// with nothing held, kept or retired, and counts as one made by value does: a hold counted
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
        assert_eq!(open.state.lock().held, 0, "its release let it go");
        assert!(open.retire(), "an empty count's owner gives its place back");
        // SAFETY: the count was made in `place` and nothing borrows it past here.
        unsafe { place.assume_init_drop() };
    }

    /// An owner's count is open while a hold counted in it stands, and an owner still holding its
    /// place keeps it whatever is let go of. Turned red by a hold's drop that tells no count, or
    /// one that gives the place back under its owner.
    #[test]
    fn a_hold_is_counted_until_it_is_let_go_of() {
        let owner = Owner::default();
        let first = owner_of(&owner).hold();
        let second = owner_of(&owner).hold();
        assert_eq!(held(&owner), 2, "each hold counts once");
        drop(first);
        assert_eq!(held(&owner), 1);
        drop(second);
        assert_eq!(held(&owner), 0);
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            0,
            "an owner still held keeps its place"
        );
    }

    /// An owner that lets go of its place while holds stand leaves the place to the last of them,
    /// which gives it back once. Turned red by a place given back under a hold, or never.
    #[test]
    fn the_last_hold_gives_back_the_place_its_owner_let_go_of() {
        let owner = Owner::default();
        let first = owner_of(&owner).hold();
        let second = owner_of(&owner).hold();
        assert!(!owner.open.retire(), "two holds stand");
        drop(first);
        assert_eq!(owner.given_back.load(Ordering::SeqCst), 0, "one still held");
        drop(second);
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            1,
            "the last hold gave the place back"
        );
    }

    /// An owner that lets go of its place with nothing held gives it back itself: no hold let go
    /// of before does.
    #[test]
    fn an_owner_with_nothing_held_gives_its_place_back_itself() {
        let owner = Owner::default();
        drop(owner_of(&owner).hold());
        assert!(owner.open.retire(), "none is held");
        assert_eq!(
            owner.given_back.load(Ordering::SeqCst),
            0,
            "the hold, let go of before its owner, gave nothing back"
        );
    }

    /// A closure runs its program's drop once as it goes, and one the program gave no drop goes
    /// with none. Turned red by a release that runs the drop twice or not at all.
    #[test]
    fn a_closure_runs_its_drop_once() {
        let dropped = AtomicUsize::new(0);
        drop(closure(&dropped));
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        drop(Closure::uncounted(core::ptr::null_mut(), None, None));
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "CONTROL: no drop to run");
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
