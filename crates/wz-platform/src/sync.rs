// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one lock shared state is held under, on a host and on an MCU.
//!
//! The engine port's sets (its listeners' set, the pending legs of a cancellable fan) and the
//! process's runtime limits are reached from any thread a C program calls in from, so each sits
//! behind a lock. On a host the lock is the platform's [`crate::os::Mutex`], which takes no
//! memory on any host. An MCU image has no `std`; there the
//! lock is a critical section, which the image provides by linking a `critical-section`
//! implementation, as the cooperative runtime's cells do (`wz-runtime-coop`'s `cs`). Which one is
//! chosen is the `std` feature: it adds the host lock, and without it the critical section is the
//! lock. A host library built without `std` (`os-sys`) links no `critical-section` implementation,
//! which a C library would export: its lock is the host's own too.
//!
//! The API is a closure ([`Lock::with`]) and not a guard, because a critical section cannot hand
//! out a guard that outlives the call that entered it. The closure form also says at every call
//! site what the engines' rule asks: nothing taken out of the set is called or dropped while the
//! lock is held, so whatever the closure returns is released after it.
//!
//! A host lock whose holder panicked is let go as it was left, and nothing reads it as poisoned:
//! every closure here leaves the state consistent before it can panic, and a C program must not
//! lose its listeners or its pending legs because an earlier callback panicked.

/// A value reached from any thread the library's calls come from, one closure at a time.
pub struct Lock<T> {
    #[cfg(any(feature = "std", feature = "os-sys"))]
    inner: crate::os::Mutex<T>,
    #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
    inner: critical_section::Mutex<core::cell::RefCell<T>>,
}

impl<T> Lock<T> {
    /// `value`, behind the lock.
    pub const fn new(value: T) -> Self {
        Self {
            #[cfg(any(feature = "std", feature = "os-sys"))]
            inner: crate::os::Mutex::new(value),
            #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
            inner: critical_section::Mutex::new(core::cell::RefCell::new(value)),
        }
    }

    /// The value `make` writes in the place it is handed and lends back, behind the lock, made in
    /// `place`. The host's lock is made where it stays, around the value written there. A critical
    /// section is no object of a kernel's and moves with its value, so there the value is made
    /// beside it and moved in once. A maker that lends back anything but the place it was handed
    /// has not written it there, and is refused with a panic.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The lock is not moved from `place` until it is dropped there.
    pub unsafe fn init_at(
        place: core::ptr::NonNull<Self>,
        make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
    ) {
        #[cfg(any(feature = "std", feature = "os-sys"))]
        {
            // SAFETY: the caller's contract is `mutex_in`'s, for the one field.
            unsafe {
                crate::os::mutex_in(
                    core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!(
                        (*place.as_ptr()).inner
                    )),
                    make,
                );
            }
        }
        #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
        {
            let mut value = core::mem::MaybeUninit::uninit();
            let field: *const T = value.as_ptr();
            let made: *const T = make(&mut value);
            assert!(
                core::ptr::eq(made, field),
                "the value is written in the place it was handed"
            );
            // SAFETY: `make` lent back the place it was handed, so it wrote the value there;
            // `place` is valid for writes of a `Self` (the caller's contract).
            unsafe { place.as_ptr().write(Self::new(value.assume_init())) }
        }
    }

    /// Run `f` on the value with the lock held, and hand back what it returns, which is released
    /// after the lock is. On a host the take and the release are each a call of the host lock's one
    /// body (`with_called`): the sets it guards are reached at a declaration or a get, never at a
    /// sample, and each of their many sites would otherwise carry the lock's exchange in line.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        #[cfg(any(feature = "std", feature = "os-sys"))]
        {
            self.inner.with_called(f)
        }
        #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
        {
            critical_section::with(|cs| f(&mut self.inner.borrow_ref_mut(cs)))
        }
    }

    /// [`Self::with`] within `wait_ns` of waiting for the lock: `None`, with nothing run, where
    /// another thread of a host holds it past that, stopped there for as long as it may be. A
    /// critical section is waited for by no caller that runs.
    pub fn with_within<R>(&self, wait_ns: u64, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        #[cfg(any(feature = "std", feature = "os-sys"))]
        {
            self.inner
                .try_lock_for(wait_ns)
                .map(|mut value| f(&mut value))
        }
        #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
        {
            let _ = wait_ns;
            Some(self.with(f))
        }
    }
}

impl<T: Default> Default for Lock<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/// A value the program's own threads reach at any moment, beside the library's calls: a [`Lock`]
/// that keeps threads out in a build of one thread too ([`wz_host_sync::ONE_THREAD`]), where a
/// host's `Lock` is a flag. In every other build of a host it is the same lock.
#[cfg(any(feature = "std", feature = "os-sys"))]
pub struct ThreadsLock<T> {
    inner: wz_host_sync::ThreadsMutex<T>,
}

/// A value the program's own threads reach at any moment, beside the library's calls: the critical
/// section keeps every context out in every build of an image, so it is the image's [`Lock`].
#[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
pub type ThreadsLock<T> = Lock<T>;

#[cfg(any(feature = "std", feature = "os-sys"))]
impl<T> ThreadsLock<T> {
    /// `value`, behind the lock.
    pub const fn new(value: T) -> Self {
        Self {
            inner: wz_host_sync::ThreadsMutex::for_threads(value),
        }
    }

    /// Run `f` on the value with the lock held, and hand back what it returns, which is released
    /// after the lock is, as [`Lock::with`] does.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        self.inner.with_called(f)
    }
}

/// The mark of a session's state lock held by the calling thread, from [`Self::enter`] to its
/// drop: an engine marks each hold of its session's lock, so that a path that would take that
/// lock again on the same thread (a place given back, a key let go of, by a drop made under the
/// lock) fails at once in a debug build instead of waiting on itself, and a place's last holder
/// can say that no session is held where it gives the place back ([`Self::any_here`]). Kept in a
/// debug build on a host; a release build, and one with no `std`, keeps nothing and reads that
/// none is held.
pub struct SessionHeld {
    #[cfg(all(feature = "std", debug_assertions))]
    session: usize,
}

/// What a debug build says of a session's lock taken again on the thread that holds it.
#[cfg(all(feature = "std", debug_assertions))]
const RETAKEN: &str = "a session's lock is taken again on the thread that holds it";

/// End the process for a session's lock taken again on the thread that holds it, the thread
/// unwinding a panic already ([`SessionHeld::enter`]): the reason on the standard error, then an
/// abort, with no drop run.
#[cfg(all(feature = "std", debug_assertions))]
#[cold]
#[inline(never)]
fn retaken_while_unwinding() -> ! {
    std::eprintln!("{RETAKEN}, while the thread unwinds a panic: the process ends here");
    std::process::abort()
}

/// The sessions each thread marks held, the innermost last; a thread holds a few at most, and
/// one past the room is not recorded, which only makes the check miss it.
#[cfg(all(feature = "std", debug_assertions))]
mod held_here {
    use core::cell::Cell;

    pub(super) const ROOM: usize = 4;

    std::thread_local! {
        pub(super) static HELD: Cell<([usize; ROOM], usize)> = const { Cell::new(([0; ROOM], 0)) };
    }
}

impl SessionHeld {
    /// Mark the session whose state lies at `session` held by this thread. A debug build fails
    /// when this thread holds it already: the lock is not reentrant, so the take would wait on
    /// itself. It fails with a panic, or, where the thread is unwinding a panic already, by ending
    /// the process at once: a second unwind would run the drops between this take and the first
    /// panic's, which let go of the session this thread still holds or wait on it, and such a drop
    /// waited until the run's time was out where the failure was a test's.
    pub fn enter(session: *const ()) -> Self {
        #[cfg(all(feature = "std", debug_assertions))]
        {
            let session = session as usize;
            held_here::HELD.with(|held| {
                let (mut sessions, len) = held.get();
                let taken = sessions.get(..len).unwrap_or(&[]);
                let again = taken.contains(&session);
                if again && std::thread::panicking() {
                    retaken_while_unwinding();
                }
                debug_assert!(!again, "{RETAKEN}");
                if let Some(slot) = sessions.get_mut(len) {
                    *slot = session;
                    held.set((sessions, len.saturating_add(1)));
                }
            });
            Self { session }
        }
        #[cfg(not(all(feature = "std", debug_assertions)))]
        {
            let _ = session;
            Self {}
        }
    }

    /// Whether this thread holds the lock of the session whose state lies at `session`, as far as
    /// the marks say: `None` where they cannot tell, which is a release build, one with no `std`,
    /// and a thread that holds more sessions than its marks have room for.
    pub fn held_on_this_thread(session: *const ()) -> Option<bool> {
        #[cfg(all(feature = "std", debug_assertions))]
        {
            let session = session as usize;
            held_here::HELD.with(|held| {
                let (sessions, len) = held.get();
                let taken = sessions.get(..len).unwrap_or(&[]);
                if taken.contains(&session) {
                    Some(true)
                } else if len >= held_here::ROOM {
                    None
                } else {
                    Some(false)
                }
            })
        }
        #[cfg(not(all(feature = "std", debug_assertions)))]
        {
            let _ = session;
            None
        }
    }

    /// Whether this thread holds any session's lock, as far as the marks say: never in a release
    /// build.
    pub fn any_here() -> bool {
        #[cfg(all(feature = "std", debug_assertions))]
        {
            held_here::HELD.with(|held| held.get().1 != 0)
        }
        #[cfg(not(all(feature = "std", debug_assertions)))]
        {
            false
        }
    }
}

impl Drop for SessionHeld {
    fn drop(&mut self) {
        #[cfg(all(feature = "std", debug_assertions))]
        held_here::HELD.with(|held| {
            let (mut sessions, len) = held.get();
            let taken = sessions.get(..len).unwrap_or(&[]);
            if let Some(at) = taken.iter().rposition(|&s| s == self.session) {
                // The marks are let go of in any order a program's guards drop in.
                let last = len.saturating_sub(1);
                sessions.copy_within(at.saturating_add(1)..len, at);
                if let Some(slot) = sessions.get_mut(last) {
                    *slot = 0;
                }
                held.set((sessions, last));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock the program's own threads reach keeps a thread out while another holds it, in every
    /// schedule of the two and in a build of one thread too. Turned red by a `ThreadsLock` over the
    /// build's lock, a flag in a build of one thread, whose take fails while another thread holds it.
    #[cfg(any(feature = "std", feature = "os-sys"))]
    #[test]
    fn a_threads_lock_keeps_a_thread_out_in_every_build() {
        use wz_host_sync::model::{check, scope, switch_point};

        check(|| {
            let lock = ThreadsLock::new(0_u32);
            let count = || {
                lock.with(|value| {
                    let before = *value;
                    switch_point();
                    *value = before + 1;
                });
            };
            scope(|threads| {
                threads.spawn(count);
                threads.spawn(count);
            });
            assert_eq!(lock.with(|value| *value), 2);
        });
    }

    /// A session marked held is held on its thread until its mark is dropped, another session may
    /// be held inside it, and a release build reads none.
    #[test]
    fn a_session_is_held_from_its_mark_to_its_drop() {
        let one = 1_u8;
        let other = 2_u8;
        assert!(!SessionHeld::any_here());
        let outer = SessionHeld::enter(core::ptr::from_ref(&one).cast());
        let inner = SessionHeld::enter(core::ptr::from_ref(&other).cast());
        assert_eq!(
            SessionHeld::any_here(),
            cfg!(all(feature = "std", debug_assertions))
        );
        drop(outer);
        assert_eq!(
            SessionHeld::any_here(),
            cfg!(all(feature = "std", debug_assertions))
        );
        drop(inner);
        assert!(
            !SessionHeld::any_here(),
            "none is held once every mark is dropped"
        );
    }

    /// A session is held on the thread that marked it and on no other, from its mark to its drop;
    /// a build that keeps no marks cannot tell.
    #[test]
    fn a_session_is_held_on_the_thread_that_marked_it_alone() {
        let one = 1_u8;
        let at = core::ptr::from_ref(&one).cast::<()>();
        let marks = cfg!(all(feature = "std", debug_assertions));
        assert_eq!(SessionHeld::held_on_this_thread(at), marks.then_some(false));
        let held = SessionHeld::enter(at);
        assert_eq!(SessionHeld::held_on_this_thread(at), marks.then_some(true));
        #[cfg(feature = "std")]
        {
            let address = at.addr();
            // The marks are each thread's own, so a thread of the checker's marks and one it
            // starts reads.
            wz_host_sync::model::check(move || {
                let at = core::ptr::without_provenance::<()>(address);
                let _held = SessionHeld::enter(at);
                let elsewhere = wz_host_sync::model::scope(|scope| {
                    scope
                        .spawn(move || {
                            SessionHeld::held_on_this_thread(core::ptr::without_provenance::<()>(
                                address,
                            ))
                        })
                        .join()
                });
                assert_eq!(SessionHeld::held_on_this_thread(at), marks.then_some(true));
                assert_eq!(
                    elsewhere,
                    marks.then_some(false),
                    "another thread does not hold what this one marked"
                );
            });
        }
        drop(held);
        assert_eq!(SessionHeld::held_on_this_thread(at), marks.then_some(false));
    }

    /// A thread whose marks are full cannot tell of a session it holds no mark of, so the answer
    /// is none rather than that it is not held.
    #[cfg(all(feature = "std", debug_assertions))]
    #[test]
    fn a_thread_with_its_marks_full_cannot_tell() {
        let places = [0_u8; held_here::ROOM + 1];
        let marks: std::vec::Vec<SessionHeld> = places[..held_here::ROOM]
            .iter()
            .map(|place| SessionHeld::enter(core::ptr::from_ref(place).cast()))
            .collect();
        let unmarked = core::ptr::from_ref(&places[held_here::ROOM]).cast::<()>();
        assert_eq!(SessionHeld::held_on_this_thread(unmarked), None);
        assert_eq!(
            SessionHeld::held_on_this_thread(core::ptr::from_ref(&places[0]).cast()),
            Some(true)
        );
        drop(marks);
        assert_eq!(SessionHeld::held_on_this_thread(unmarked), Some(false));
    }

    /// A session's lock taken again on the thread that holds it fails at once in a debug build.
    #[cfg(all(feature = "std", debug_assertions))]
    #[test]
    #[should_panic(expected = "taken again on the thread that holds it")]
    fn a_session_held_twice_on_one_thread_fails() {
        let one = 1_u8;
        let _held = SessionHeld::enter(core::ptr::from_ref(&one).cast());
        let _again = SessionHeld::enter(core::ptr::from_ref(&one).cast());
    }

    /// What the child run of the test below sets, so that it takes the lock again; a run of the
    /// ignored tests that does not set it runs nothing.
    #[cfg(all(unix, feature = "std", debug_assertions))]
    const RETAKE_CHILD: &str = "WZ_PLATFORM_RETAKE_CHILD";

    /// What a drop the child sets beside its second take says once it runs.
    #[cfg(all(unix, feature = "std", debug_assertions))]
    const UNWOUND: &str = "a drop past the second take ran";

    /// The child run of the test below: a thread that holds a session's mark panics, and a drop
    /// that unwind runs takes the mark again, beside a value whose drop says it ran.
    #[cfg(all(unix, feature = "std", debug_assertions))]
    #[test]
    #[ignore = "the child run of a_session_taken_again_while_unwinding_ends_the_process_at_once"]
    fn retake_while_unwinding_child() {
        struct SaysItRan;
        impl Drop for SaysItRan {
            fn drop(&mut self) {
                std::eprintln!("{UNWOUND}");
            }
        }
        struct TakesAgain(usize);
        impl Drop for TakesAgain {
            fn drop(&mut self) {
                let _ran = SaysItRan;
                let _again = SessionHeld::enter(self.0 as *const ());
            }
        }
        if std::env::var_os(RETAKE_CHILD).is_none() {
            return;
        }
        let one = 1_u8;
        let at = core::ptr::from_ref(&one).cast::<()>();
        let _held = SessionHeld::enter(at);
        let _takes = TakesAgain(at as usize);
        panic!("the holder of the session panics");
    }

    /// A session's lock taken again on the thread that holds it, while the thread unwinds a panic,
    /// ends the process at once and says why, with no drop run past the take: a second unwind
    /// would run the drops between the take and the first panic's, which in an engine let go of
    /// the session this thread still holds or wait on it. Read off a child run of this binary,
    /// since the end is the process's. Turned red by a take that panics again, whose unwind runs
    /// the drop the child set beside it before the process ends.
    #[cfg(all(unix, feature = "std", debug_assertions))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs this binary again as a child process, which the interpreter \
                  cannot start"
    )]
    fn a_session_taken_again_while_unwinding_ends_the_process_at_once() {
        use std::os::unix::process::ExitStatusExt;
        // The signal an abort ends a process with on every unix host.
        const SIGABRT: i32 = 6;
        let ran = wz_host_test_support::child_test("sync::tests::retake_while_unwinding_child")
            .env(RETAKE_CHILD, "1")
            .env("RUST_BACKTRACE", "0")
            .output()
            .expect("the child run starts");
        let said = std::string::String::from_utf8_lossy(&ran.stderr);
        assert_eq!(
            ran.status.signal(),
            Some(SIGABRT),
            "the child run aborted: {said}"
        );
        assert!(said.contains(RETAKEN), "the abort says why: {said}");
        assert!(!said.contains(UNWOUND), "no drop ran past the take: {said}");
    }

    #[test]
    fn what_the_closure_returns_is_handed_back() {
        let lock = Lock::new(alloc::vec![1, 2]);
        let taken = lock.with(|v| v.pop());
        assert_eq!(taken, Some(2));
        assert_eq!(lock.with(|v| v.len()), 1);
    }

    #[cfg(feature = "std")]
    #[test]
    fn a_host_lock_a_panic_let_go_still_holds_its_value() {
        let lock = Lock::new(7);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            lock.with(|_| panic!("the holder panics with the lock held"))
        }));
        assert!(unwound.is_err(), "CONTROL: the holder panicked");
        assert_eq!(
            lock.with(|v| *v),
            7,
            "the value outlives the panic that let its lock go"
        );
    }
}
