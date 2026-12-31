// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A closure of the program's that the library calls again and again until it lets go of it: a
//! call, a drop and the context both are handed.
//!
//! The library owns the closure from the moment it is handed one, and lets go of it once, by
//! running its drop: after the last call of it has returned, and with no lock of the library held.
//! A closure is let go of when another takes its place, when its place is cleared, and when the
//! place itself goes. None of them waits for a call that runs, so a closure may be let go of from
//! inside its own call.
//!
//! ## How the last call is found
//!
//! A call in flight is announced by a record on its caller's stack, linked to the records of the
//! other calls of the same closure under the lock the closure is held behind. It is the
//! announcement of a hazard pointer (Michael, "Hazard Pointers: Safe Memory Reclamation for
//! Lock-Free Objects", 2004) with the list behind a lock. What differs is who reclaims: letting go
//! of a closure that is being called leaves it to its calls, and the last of them to return runs the
//! drop. So nothing is kept for a closure let go of, however many are at once.
//!
//! A [`Place`] is the three words of the closure it holds. While the closure is called they are in
//! the records, and the place names the first of those instead, so the announcements take none of
//! the place's memory.

use core::ffi::c_void;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ptr::NonNull;

/// The program's drop: the library calls the closure no more, and its context is the program's.
pub type DropFn = unsafe extern "C" fn(context: *mut c_void);

/// What a closure is made of.
#[derive(Clone, Copy)]
struct Words<F> {
    call: F,
    drop: Option<DropFn>,
    context: *mut c_void,
}

/// A closure of the program's, owned: letting it go runs its drop.
pub struct Closure<F>(Words<F>);

// SAFETY: the program owns the thread-safety of the call and the drop and the lifetime of the
// context, the contract of [`Closure::new`]; the context is opaque here and only handed back.
unsafe impl<F: Send> Send for Closure<F> {}

impl<F> Closure<F> {
    /// The closure of `call`, `drop` and `context`.
    ///
    /// # Safety
    /// `call` is safe to call with `context` from every thread the holder calls it on, and `drop`
    /// from any thread, until `drop` has run; `context` stays valid as long.
    pub const unsafe fn new(call: F, drop: Option<DropFn>, context: *mut c_void) -> Self {
        Self(Words {
            call,
            drop,
            context,
        })
    }
}

impl<F: Copy> Closure<Option<F>> {
    /// The closure where it has a call; one without is let go of here.
    pub fn with_its_call(self) -> Option<Closure<F>> {
        let Words {
            call,
            drop,
            context,
        } = self.0;
        let call = call?;
        let _ = ManuallyDrop::new(self);
        Some(Closure(Words {
            call,
            drop,
            context,
        }))
    }
}

impl<F> Drop for Closure<F> {
    fn drop(&mut self) {
        if let Some(drop) = self.0.drop {
            // SAFETY: the contract of `new`; an owned closure is let go of once.
            unsafe { drop(self.0.context) }
        }
    }
}

/// One call in flight, on its caller's stack while it runs, in the ring of the calls of its
/// closure. Read and written under the lock of the closure's holder alone.
struct Call<F> {
    words: Words<F>,
    before: NonNull<Call<F>>,
    after: NonNull<Call<F>>,
    /// Whether the closure's place let go of it: the last of the ring to return runs the drop.
    let_go: bool,
}

/// What a place holds.
enum Held<F> {
    Nothing,
    /// A closure no call of which runs.
    Idle(Words<F>),
    /// A closure being called, whose words are in the records of its calls: one of them.
    Called(NonNull<Call<F>>),
}

/// A place for one closure at a time, behind the lock of what holds it ([`Holds`]).
pub struct Place<F: Copy> {
    /// Written where the closure held is not being called, and nowhere else.
    call: Option<F>,
    drop: Option<DropFn>,
    /// The closure's context beside `call`; without one, a record of the closure's calls, or null
    /// in an empty place.
    at: *mut c_void,
}

// SAFETY: as [`Closure`]'s for the closure held; a record named is reached under the lock of the
// place's holder alone, and stays where it is until its caller took it off the ring.
unsafe impl<F: Copy + Send> Send for Place<F> {}

impl<F: Copy> Place<F> {
    /// An empty place.
    pub const fn new() -> Self {
        Self {
            call: None,
            drop: None,
            at: core::ptr::null_mut(),
        }
    }

    /// The place `closure` is held in.
    pub fn holding(closure: Closure<F>) -> Self {
        let mut place = Self::new();
        // An empty place lets go of nothing.
        drop(place.put(Some(closure)));
        place
    }

    /// Hold `closure`, or none, in place of the one held, which is let go of: handed back, for the
    /// caller to drop once it holds no lock, or left to the last of its calls in flight.
    #[must_use = "its drop is the program's, run with no lock held"]
    pub fn put(&mut self, closure: Option<Closure<F>>) -> Option<Closure<F>> {
        let ended = match self.held() {
            Held::Idle(words) => Some(Closure(words)),
            Held::Nothing | Held::Called(_) => {
                self.leave_to_its_calls();
                None
            }
        };
        self.set(match closure {
            Some(closure) => Held::Idle(ManuallyDrop::new(closure).0),
            None => Held::Nothing,
        });
        ended
    }

    /// Let go of the closure held where it is being called, which leaves it to the last of its
    /// calls and the place empty; one no call of which runs is held still.
    pub fn leave_to_its_calls(&mut self) {
        let Held::Called(first) = self.held() else {
            return;
        };
        let mut at = first;
        loop {
            // SAFETY: a record on the ring is live, reached under the holder's lock (`enter`).
            let call = unsafe { at.as_mut() };
            call.let_go = true;
            at = call.after;
            if at == first {
                break;
            }
        }
        self.set(Held::Nothing);
    }

    fn held(&self) -> Held<F> {
        match self.call {
            Some(call) => Held::Idle(Words {
                call,
                drop: self.drop,
                context: self.at,
            }),
            None => NonNull::new(self.at.cast()).map_or(Held::Nothing, Held::Called),
        }
    }

    fn set(&mut self, held: Held<F>) {
        (self.call, self.drop, self.at) = match held {
            Held::Nothing => (None, None, core::ptr::null_mut()),
            Held::Idle(words) => (Some(words.call), words.drop, words.context),
            Held::Called(call) => (None, None, call.as_ptr().cast()),
        };
    }

    /// Announce a call of the closure held in a record written at `record`: what to call, or
    /// `None`, nothing written, where the place is empty.
    ///
    /// # Safety
    /// `record` is valid for a write of a record, which stays there, reached by nothing but this
    /// module under the holder's lock, until [`leave`] took it off the ring.
    unsafe fn enter(&mut self, record: NonNull<Call<F>>) -> Option<Words<F>> {
        let (words, before, after) = match self.held() {
            Held::Nothing => return None,
            Held::Idle(words) => (words, record, record),
            // SAFETY: a record on the ring is live, reached under the holder's lock.
            Held::Called(first) => unsafe {
                let Call { words, before, .. } = *first.as_ref();
                (words, before, first)
            },
        };
        // SAFETY: the caller's for `record`, which its own ring links to itself; the others are
        // records on the ring.
        unsafe {
            record.as_ptr().write(Call {
                words,
                before,
                after,
                let_go: false,
            });
            (*before.as_ptr()).after = record;
            (*after.as_ptr()).before = record;
        }
        if before == record {
            self.set(Held::Called(record));
        }
        Some(words)
    }
}

impl<F: Copy> Default for Place<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: Copy> Drop for Place<F> {
    /// Its closure goes with it. No call of it runs: each borrows the lock the place is behind.
    fn drop(&mut self) {
        drop(self.put(None));
    }
}

/// What holds closures behind a lock, each in a place of its own.
///
/// # Safety
/// While the closure a name was given for is held, the name gives its place, wherever that moved.
pub unsafe trait Holds {
    /// The function a closure is called through.
    type Call: Copy;
    /// What names a closure held here.
    type Name: Copy;

    /// The place of the closure `name` names.
    fn place(&mut self, name: Self::Name) -> Option<&mut Place<Self::Call>>;
}

// SAFETY: it is the one place there is.
unsafe impl<F: Copy> Holds for Place<F> {
    type Call = F;
    type Name = ();

    fn place(&mut self, (): ()) -> Option<&mut Place<F>> {
        Some(self)
    }
}

/// The lock a holder of closures is behind.
///
/// # Safety
/// Every `with` of one lock lends the same holder, to one caller at a time, and nothing else
/// reaches it while the lock is borrowed.
pub unsafe trait Locked<H> {
    /// Run `f` on the holder with the lock held.
    fn with<R>(&self, f: impl FnOnce(&mut H) -> R) -> R;
}

// SAFETY: the host's lock lends what it guards to its holder alone.
#[cfg(any(feature = "std", feature = "host-sync", test))]
unsafe impl<H> Locked<H> for wz_host_sync::Mutex<H> {
    fn with<R>(&self, f: impl FnOnce(&mut H) -> R) -> R {
        f(&mut self.lock())
    }
}

/// Call the closure `name` names, with no lock held while `run` runs, and let go of it after if it
/// was let go of meanwhile and no other call of it runs. `None` where `name` names none.
pub fn call<H: Holds, R>(
    holder: &impl Locked<H>,
    name: impl FnOnce(&mut H) -> Option<H::Name>,
    run: impl FnOnce(H::Call, *mut c_void) -> R,
) -> Option<R> {
    let mut record = MaybeUninit::<Call<H::Call>>::uninit();
    let record = NonNull::from(&mut record).cast();
    let (name, words) = holder.with(|held| {
        let name = name(held)?;
        // SAFETY: the record lies in this frame, and `leaving` takes it off the ring before the
        // frame goes, on an unwinding call too.
        let words = unsafe { held.place(name)?.enter(record) }?;
        Some((name, words))
    })?;
    let leaving = Leaving {
        holder,
        name,
        record,
    };
    let answer = run(words.call, words.context);
    drop(leaving);
    Some(answer)
}

/// A call that is returning, or unwinding.
struct Leaving<'h, H: Holds, L: Locked<H>> {
    holder: &'h L,
    name: H::Name,
    record: NonNull<Call<H::Call>>,
}

impl<H: Holds, L: Locked<H>> Drop for Leaving<'_, H, L> {
    fn drop(&mut self) {
        // SAFETY: the record `call` announced under this name, taken off once.
        let last = self
            .holder
            .with(|held| unsafe { leave(held, self.name, self.record) });
        drop(last);
    }
}

/// Take `record`, a call of the closure `name` named, off its ring: the closure, where its place
/// let go of it and this was the last of its calls.
///
/// # Safety
/// `record` was announced in the place `name` named in `held` (`Place::enter`) and is on the ring.
unsafe fn leave<H: Holds>(
    held: &mut H,
    name: H::Name,
    record: NonNull<Call<H::Call>>,
) -> Option<Closure<H::Call>> {
    // SAFETY: the caller's; the records beside it are on the ring, so live.
    let Call {
        words,
        before,
        after,
        let_go,
    } = unsafe { record.as_ptr().read() };
    let alone = after == record;
    // SAFETY: as above.
    unsafe {
        (*before.as_ptr()).after = after;
        (*after.as_ptr()).before = before;
    }
    if let_go {
        // Made only where it is handed back: a closure made and not handed back is dropped, here
        // under the lock and beside the calls that still run.
        return alone.then(|| Closure(words));
    }
    let place = held.place(name)?;
    place.set(if alone {
        Held::Idle(words)
    } else {
        Held::Called(after)
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::model::{check, scope, switch_point};
    use wz_host_sync::Mutex;

    type CallFn = fn(&'static Program);

    /// What a test's closure saw of itself.
    struct Program {
        place: &'static Mutex<Place<CallFn>>,
        running: AtomicUsize,
        calls: AtomicUsize,
        drops: AtomicUsize,
        /// The most calls that ran as its drop did.
        running_at_the_drop: AtomicUsize,
        then: Option<&'static Program>,
    }

    impl Program {
        fn over(
            place: &'static Mutex<Place<CallFn>>,
            then: Option<&'static Program>,
        ) -> &'static Self {
            Box::leak(Box::new(Self {
                place,
                running: AtomicUsize::new(0),
                calls: AtomicUsize::new(0),
                drops: AtomicUsize::new(0),
                running_at_the_drop: AtomicUsize::new(0),
                then,
            }))
        }

        fn closure(&'static self, call: CallFn) -> Closure<CallFn> {
            // SAFETY: the calls and the drop touch only the leaked context's atomics.
            unsafe { Closure::new(call, Some(on_drop), (self as *const Self).cast_mut().cast()) }
        }

        fn dropped(&self) -> usize {
            self.drops.load(Ordering::SeqCst)
        }

        /// The drop ran once, when no call did.
        fn is_let_go_of(&self) {
            assert_eq!(self.dropped(), 1, "dropped once");
            assert_eq!(self.running_at_the_drop.load(Ordering::SeqCst), 0);
        }
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        // SAFETY: a leaked `Program`.
        let program: &'static Program = unsafe { &*context.cast() };
        program
            .running_at_the_drop
            .fetch_max(program.running.load(Ordering::SeqCst), Ordering::SeqCst);
        program.drops.fetch_add(1, Ordering::SeqCst);
        // A drop holds no lock of the library's: the place is reached from inside it.
        drop(program.place.lock());
    }

    fn runs(program: &'static Program) {
        program.running.fetch_add(1, Ordering::SeqCst);
        switch_point();
        program.calls.fetch_add(1, Ordering::SeqCst);
        program.running.fetch_sub(1, Ordering::SeqCst);
    }

    /// Clears its own place, or puts the closure it was told there.
    fn leaves(program: &'static Program) {
        program.running.fetch_add(1, Ordering::SeqCst);
        put(program.place, program.then.map(|then| then.closure(leaves)));
        assert_eq!(program.dropped(), 0, "its own call has not returned");
        program.calls.fetch_add(1, Ordering::SeqCst);
        program.running.fetch_sub(1, Ordering::SeqCst);
    }

    fn place() -> &'static Mutex<Place<CallFn>> {
        Box::leak(Box::new(Mutex::new(Place::new())))
    }

    fn put(place: &Mutex<Place<CallFn>>, closure: Option<Closure<CallFn>>) {
        let let_go = place.lock().put(closure);
        drop(let_go);
    }

    fn call_it(place: &Mutex<Place<CallFn>>) -> bool {
        call(
            place,
            |_| Some(()),
            |call, context| {
                // SAFETY: a leaked `Program`.
                call(unsafe { &*context.cast::<Program>() });
            },
        )
        .is_some()
    }

    /// A place takes the memory of the closure it holds and no more. Turned red by a word kept beside
    /// it for its calls.
    #[test]
    fn a_place_is_the_words_of_its_closure() {
        assert_eq!(
            core::mem::size_of::<Place<DropFn>>(),
            3 * core::mem::size_of::<usize>()
        );
    }

    /// Calls that overlap, under every schedule of three, leave the closure held as it was: called
    /// again after them, and dropped once as it is cleared. Turned red by a ring that loses a record,
    /// or by words the last call does not put back.
    #[test]
    fn a_closure_called_by_many_at_once_is_held_after_them() {
        check(|| {
            let place = place();
            let program = Program::over(place, None);
            put(place, Some(program.closure(runs)));
            scope(|scope| {
                let one = scope.spawn(|| call_it(place));
                let two = scope.spawn(|| call_it(place));
                assert!(call_it(place));
                assert!(one.join() && two.join());
            });
            assert_eq!(program.dropped(), 0);
            assert!(call_it(place));
            assert_eq!(program.calls.load(Ordering::SeqCst), 4);
            put(place, None);
            program.is_let_go_of();
        });
    }

    /// A closure no call of which runs is dropped as it leaves its place, by a replacement and by a
    /// clear, and one that leaves from inside its own call after that call, however many leave in
    /// one. Turned red by a drop under the lock, one inside the call, or one left out.
    #[test]
    fn a_closure_is_dropped_once_by_whichever_way_it_leaves() {
        check(|| {
            let place = place();
            let (first, second) = (Program::over(place, None), Program::over(place, None));
            assert!(!call_it(place), "no closure, no call");
            put(place, Some(first.closure(runs)));
            assert!(call_it(place));
            assert_eq!(first.dropped(), 0, "CONTROL: held");
            put(place, Some(second.closure(runs)));
            first.is_let_go_of();
            put(place, None);
            second.is_let_go_of();
            put(place, None);
            assert!(!call_it(place));

            let last = Program::over(place, None);
            let next = Program::over(place, Some(last));
            put(place, Some(next.closure(leaves)));
            assert!(call_it(place));
            next.is_let_go_of();
            assert_eq!(last.dropped(), 0, "the one it put there is held");
            assert!(call_it(place));
            last.is_let_go_of();
            assert!(!call_it(place), "it cleared its own place");
        });
    }

    /// Two calls beside a replacement and a clear, under every schedule of the three: each closure
    /// is dropped once, when no call of it runs. Turned red by a replacement that drops a closure
    /// being called, by a call that drops one another call still runs, or by two that both do.
    #[test]
    fn a_closure_let_go_of_beside_its_calls_is_dropped_by_the_last() {
        let left_to_a_call = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&left_to_a_call);
        check(move || {
            let place = place();
            let (first, second) = (Program::over(place, None), Program::over(place, None));
            put(place, Some(first.closure(runs)));
            scope(|scope| {
                let one = scope.spawn(|| call_it(place));
                let two = scope.spawn(|| call_it(place));
                put(place, Some(second.closure(runs)));
                counted.fetch_add(usize::from(first.dropped() == 0), Ordering::SeqCst);
                put(place, None);
                let called = usize::from(one.join()) + usize::from(two.join());
                assert_eq!(
                    first.calls.load(Ordering::SeqCst) + second.calls.load(Ordering::SeqCst),
                    called
                );
            });
            first.is_let_go_of();
            second.is_let_go_of();
        });
        assert!(
            left_to_a_call.load(Ordering::SeqCst) > 0,
            "CONTROL: no schedule let go of a closure being called"
        );
    }

    /// A call that unwinds is off the list: the closure is dropped as it leaves its place after.
    /// Turned red by a record left behind by an unwinding call.
    #[test]
    fn a_call_that_unwinds_leaves_no_record() {
        fn unwinds(_: &'static Program) {
            std::panic::resume_unwind(Box::new(()));
        }
        let place = place();
        let program = Program::over(place, None);
        put(place, Some(program.closure(unwinds)));
        assert!(
            std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| call_it(place))).is_err()
        );
        assert_eq!(program.dropped(), 0, "held still");
        put(place, None);
        program.is_let_go_of();
    }
}
