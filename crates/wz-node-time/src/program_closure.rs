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
//! A call in flight is announced: a record of it lies on the caller's stack, linked into a list
//! under the lock the closure is held behind ([`Calls`]). It is the announcement of a hazard
//! pointer (Michael, "Hazard Pointers: Safe Memory Reclamation for Lock-Free Objects", 2004) with
//! the list behind a lock. What differs is who reclaims: letting go of a closure that is being
//! called leaves it to the calls, and the last of them to return runs the drop, from the copy of
//! the closure its caller holds. So nothing is kept for a closure let go of, however many are at
//! once, and a held closure costs what it is and a place one word for the head of the list.

use core::ffi::c_void;
use core::mem;
use core::ptr::NonNull;

use wz_host_sync::Mutex;

/// The program's drop: the library calls the closure no more, and its context is the program's.
pub type DropFn = unsafe extern "C" fn(context: *mut c_void);

/// What a closure is made of, copied out for a call.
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

impl<F> Drop for Closure<F> {
    fn drop(&mut self) {
        if let Some(drop) = self.0.drop {
            // SAFETY: the contract of `new`; an owned closure is let go of once.
            unsafe { drop(self.0.context) }
        }
    }
}

/// One call in flight, on its caller's stack while it runs.
struct Call {
    registration: u32,
    next: Option<NonNull<Call>>,
}

/// The calls in flight of the closures held behind one lock.
pub(crate) struct Calls {
    first: Option<NonNull<Call>>,
}

// SAFETY: the list is reached only under the lock it is held behind, and a record stays where it
// is until its caller has taken it off the list.
unsafe impl Send for Calls {}

impl Calls {
    pub(crate) const fn new() -> Self {
        Self { first: None }
    }

    /// Whether a call of `registration` is in flight.
    fn running(&self, registration: u32) -> bool {
        let mut at = self.first;
        while let Some(call) = at {
            // SAFETY: a record on the list is live (`enter`).
            let call = unsafe { call.as_ref() };
            if call.registration == registration {
                return true;
            }
            at = call.next;
        }
        false
    }

    /// Put `call` on the list.
    ///
    /// # Safety
    /// The record stays live and unmoved, reached by nothing else, until `leave` took it off.
    unsafe fn enter(&mut self, mut call: NonNull<Call>) {
        // SAFETY: the caller's.
        unsafe { call.as_mut() }.next = self.first;
        self.first = Some(call);
    }

    /// Take `call` off the list.
    fn leave(&mut self, call: NonNull<Call>) {
        let mut link = &mut self.first;
        while let Some(mut at) = *link {
            // SAFETY: a record on the list is live (`enter`), and the list is this borrow's alone.
            let record = unsafe { at.as_mut() };
            if at == call {
                *link = record.next;
                return;
            }
            link = &mut record.next;
        }
    }

    /// Let go of `closure`, which was `registration` and is held no more: handed back, for the
    /// caller to drop once it holds no lock, or left to the last of its calls in flight.
    #[must_use = "its drop is the program's, run with no lock held"]
    pub(crate) fn let_go<F>(&self, registration: u32, closure: Closure<F>) -> Option<Closure<F>> {
        if self.running(registration) {
            mem::forget(closure);
            None
        } else {
            Some(closure)
        }
    }
}

/// What holds closures behind a lock, each under a registration no other it ever held has.
pub(crate) trait Holds {
    /// The function a closure is called through.
    type Call: Copy;

    /// The calls in flight of its closures.
    fn calls(&mut self) -> &mut Calls;

    /// Whether the closure of `registration` is held.
    fn holds(&self, registration: u32) -> bool;
}

/// Call the closure `pick` names, with no lock held while `run` runs, and let go of it after if it
/// was let go of meanwhile and no other call of it runs. `None` where `pick` names none.
pub(crate) fn call<H: Holds, R>(
    holder: &Mutex<H>,
    pick: impl for<'h> FnOnce(&'h H) -> Option<(u32, &'h Closure<H::Call>)>,
    run: impl FnOnce(H::Call, *mut c_void) -> R,
) -> Option<R> {
    let mut record = Call {
        registration: 0,
        next: None,
    };
    let words;
    let record = {
        let mut held = holder.lock();
        let (registration, closure) = pick(&held)?;
        words = closure.0;
        record.registration = registration;
        let record = NonNull::from(&mut record);
        // SAFETY: the record lies in this frame, and `leaving` takes it off before the frame goes,
        // on an unwinding call too.
        unsafe { held.calls().enter(record) };
        record
    };
    let leaving = Leaving {
        holder,
        record,
        words,
    };
    let answer = run(words.call, words.context);
    drop(leaving);
    Some(answer)
}

/// A call that is returning, or unwinding.
struct Leaving<'h, H: Holds> {
    holder: &'h Mutex<H>,
    record: NonNull<Call>,
    words: Words<H::Call>,
}

impl<H: Holds> Drop for Leaving<'_, H> {
    fn drop(&mut self) {
        let last = {
            let mut held = self.holder.lock();
            held.calls().leave(self.record);
            // SAFETY: the record lies in the frame this lies in, off the list now.
            let registration = unsafe { self.record.as_ref() }.registration;
            !held.holds(registration) && !held.calls().running(registration)
        };
        if last {
            // It was left to its calls (`Calls::let_go`), and this is the last.
            drop(Closure(self.words));
        }
    }
}

/// A place for one closure at a time.
#[cfg(any(feature = "resource-snapshot", test))]
pub(crate) struct Place<F> {
    held: Option<Closure<F>>,
    /// Moves on with every closure put here.
    registration: u32,
    calls: Calls,
}

#[cfg(any(feature = "resource-snapshot", test))]
impl<F> Place<F> {
    pub(crate) const fn new() -> Self {
        Self {
            held: None,
            registration: 0,
            calls: Calls::new(),
        }
    }

    /// Hold `closure`, or none, in place of the one held, which is let go of ([`Calls::let_go`]).
    #[must_use = "its drop is the program's, run with no lock held"]
    pub(crate) fn put(&mut self, closure: Option<Closure<F>>) -> Option<Closure<F>> {
        let ended = self.registration;
        self.registration = ended.wrapping_add(1);
        let ended_closure = mem::replace(&mut self.held, closure)?;
        self.calls.let_go(ended, ended_closure)
    }

    /// The closure held, as [`call`] picks it.
    pub(crate) fn held(&self) -> Option<(u32, &Closure<F>)> {
        self.held.as_ref().map(|held| (self.registration, held))
    }

    /// [`Holds::calls`] of the holder this place is in.
    pub(crate) fn calls(&mut self) -> &mut Calls {
        &mut self.calls
    }

    /// [`Holds::holds`] of the holder this place is in.
    pub(crate) fn holds(&self, registration: u32) -> bool {
        self.held.is_some() && self.registration == registration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::model::{check, scope, switch_point};

    type CallFn = fn(&'static Program);

    impl Holds for Place<CallFn> {
        type Call = CallFn;

        fn calls(&mut self) -> &mut Calls {
            Place::calls(self)
        }

        fn holds(&self, registration: u32) -> bool {
            Place::holds(self, registration)
        }
    }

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
        let _ = program.place.lock().held().is_some();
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
        call(place, Place::held, |call, context| {
            // SAFETY: a leaked `Program`.
            call(unsafe { &*context.cast::<Program>() });
        })
        .is_some()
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
