// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A set of threads, each in it for as long as a frame of its own runs: what a thread-local mark
//! would be, for a build an MCU kernel gives no thread-local storage.
//!
//! The first thread to enter holds the owner's word ([`super::current_word`]), so the case of one
//! thread is answered with atomics. A thread that enters while another holds the word is linked
//! into a list under a lock, its link lying in its own frame for as long as it is in the set, so
//! any number of threads are in it at once with nothing reserved for them, nothing taken of the
//! heap, and none refused. A thread already in the set enters again with nothing done, so its
//! entries nest.

use core::cell::Cell;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::sync::Lock;

/// What the owner's word holds while no thread holds it: no thread's word is 0.
const NO_THREAD: usize = 0;

/// The threads inside a section now, each for as long as its [`ThreadSet::within`] runs.
pub struct ThreadSet {
    /// The word of the thread that holds the owner's place, or [`NO_THREAD`].
    owner: AtomicUsize,
    /// How many threads `others` holds: each thread counts itself in after it is linked and out
    /// before it is taken out, so a thread in the list always reads its own count in it.
    beside: AtomicUsize,
    /// The threads in the set beside the owner.
    others: Lock<Others>,
}

/// A thread in the set beside the owner: its link in [`ThreadSet::others`], which lies in the
/// thread's frame of [`ThreadSet::within`] and is taken out of the list before that frame ends.
struct Link {
    word: usize,
    /// The next thread of the list, null for none; written only under the list's lock.
    next: Cell<*const Link>,
}

/// The first thread of the list of those beside the owner, null for none.
struct Others(*const Link);

// SAFETY: the links are reached only under the lock that holds this head, and each stands in its
// thread's frame for as long as it is linked (`Link`), so whichever thread holds the lock reads
// and writes links that stand, one thread at a time.
unsafe impl Send for Others {}

impl ThreadSet {
    /// A set no thread is in.
    pub const fn new() -> Self {
        Self {
            owner: AtomicUsize::new(NO_THREAD),
            beside: AtomicUsize::new(0),
            others: Lock::new(Others(core::ptr::null())),
        }
    }

    /// Run `f` with the calling thread in the set; a thread already in it stays in it as it was,
    /// so the set holds the thread until its outermost `within` returns or unwinds.
    pub fn within<R>(&self, f: impl FnOnce() -> R) -> R {
        let word = super::current_word();
        if self.holds(word) {
            return f();
        }
        if self
            .owner
            .compare_exchange(NO_THREAD, word, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            let _owning = Owning(self);
            return f();
        }
        let link = Link {
            word,
            next: Cell::new(core::ptr::null()),
        };
        let _linked = Linked::link(self, &link);
        f()
    }

    /// Whether the calling thread is in the set now.
    pub fn holds_current(&self) -> bool {
        self.holds(super::current_word())
    }

    /// Whether the thread of `word` is in the set now.
    fn holds(&self, word: usize) -> bool {
        self.owner.load(Ordering::Acquire) == word
            || (self.beside.load(Ordering::Acquire) > 0
                && self.others.with(|others| {
                    let mut at = others.0;
                    while !at.is_null() {
                        // SAFETY: a link in the list stands until its own thread takes it out,
                        // under this lock (`Others`).
                        let link = unsafe { &*at };
                        if link.word == word {
                            return true;
                        }
                        at = link.next.get();
                    }
                    false
                }))
    }
}

impl Default for ThreadSet {
    fn default() -> Self {
        Self::new()
    }
}

/// The owner's place held by this thread, let go of as it drops.
struct Owning<'a>(&'a ThreadSet);

impl Drop for Owning<'_> {
    fn drop(&mut self) {
        self.0.owner.store(NO_THREAD, Ordering::Release);
    }
}

/// A thread's link in the list of those beside the owner, taken out as it drops, before the
/// frame the link lies in ends.
struct Linked<'a> {
    set: &'a ThreadSet,
    link: &'a Link,
}

impl<'a> Linked<'a> {
    /// Put `link` first in `set`'s list, and count it in.
    fn link(set: &'a ThreadSet, link: &'a Link) -> Self {
        set.others.with(|others| {
            link.next.set(others.0);
            others.0 = core::ptr::from_ref(link);
        });
        set.beside.fetch_add(1, Ordering::AcqRel);
        Self { set, link }
    }
}

impl Drop for Linked<'_> {
    fn drop(&mut self) {
        self.set.beside.fetch_sub(1, Ordering::AcqRel);
        let gone = core::ptr::from_ref(self.link);
        self.set.others.with(|others| {
            // Read under the lock: a thread taken out after this one in the list rewrites this
            // link's `next` under it, so a `next` read before would relink a link already gone.
            let after = self.link.next.get();
            if others.0 == gone {
                others.0 = after;
                return;
            }
            let mut at = others.0;
            while !at.is_null() {
                // SAFETY: a link in the list stands until its own thread takes it out, under this
                // lock (`Others`).
                let link = unsafe { &*at };
                if link.next.get() == gone {
                    link.next.set(after);
                    return;
                }
                at = link.next.get();
            }
        });
    }
}

// Short enough for the interpreter (Layer Vmiri runs `os::`), which reads each link's life in
// another thread's frame. Not in a build of one thread, where the set's lock is a flag and no
// notification reaches a thread that waits.
#[cfg(all(test, feature = "std", not(feature = "one-thread")))]
mod tests {
    use super::*;
    use crate::os::{Condvar, Mutex};
    use wz_host_sync::model::{check, scope};

    /// The step a scenario's threads have come to, which each waits for in its turn.
    struct Steps(Mutex<u32>, Condvar);

    impl Steps {
        /// The step after the one the threads stand at is reached.
        fn reached(&self) {
            *self.0.lock() += 1;
            self.1.notify_all();
        }

        /// Wait until `step` steps were reached.
        fn wait_for(&self, step: u32) {
            let mut at = self.0.lock();
            while *at < step {
                at = self.1.wait(at);
            }
        }
    }

    /// Two threads beside the owner, each nesting a second entry, leave in the order that takes the
    /// first one out of the middle of the list and the second off its head; each is held while its
    /// frame runs and let go of as it ends. Turned red by a link left in the list after its frame
    /// ended (the interpreter reads it as a dangling read), a nested entry that links again, or a
    /// removal that loses the link after the one taken out.
    #[test]
    fn two_threads_beside_the_owner_nest_and_unlink_as_their_frames_end() {
        const FIRST_LINKED: u32 = 1;
        const BOTH_LINKED: u32 = 2;
        const FIRST_GONE: u32 = 3;
        check(|| {
            let set = ThreadSet::new();
            let steps = Steps(Mutex::new(0), Condvar::new());
            set.within(|| {
                assert!(set.holds_current(), "the owner is in the set");
                scope(|scope| {
                    scope.spawn(|| {
                        set.within(|| {
                            set.within(|| assert!(set.holds_current(), "a nested entry holds"));
                            assert_eq!(set.beside.load(Ordering::Acquire), 1, "linked once");
                            steps.reached();
                            steps.wait_for(BOTH_LINKED);
                        });
                        assert!(!set.holds_current(), "let go of as its frame ended");
                        steps.reached();
                    });
                    scope.spawn(|| {
                        steps.wait_for(FIRST_LINKED);
                        set.within(|| {
                            set.within(|| assert!(set.holds_current(), "a nested entry holds"));
                            steps.reached();
                            steps.wait_for(FIRST_GONE);
                            assert!(set.holds_current(), "still held once the other left");
                        });
                        assert!(!set.holds_current(), "let go of as its frame ended");
                    });
                });
                assert_eq!(
                    set.beside.load(Ordering::Acquire),
                    0,
                    "every link counted out"
                );
                assert!(
                    set.others.with(|others| others.0.is_null()),
                    "and taken out of the list"
                );
                assert!(set.holds_current(), "the owner is still in the set");
            });
            assert!(!set.holds_current(), "the owner let go of its place");
        });
    }

    /// A thread whose section unwinds leaves the set all the same, from the owner's place and
    /// from the list. Turned red by a mark ended only on a normal return.
    #[test]
    fn a_thread_whose_section_unwinds_leaves_the_set() {
        check(|| {
            let set = ThreadSet::new();
            let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                set.within(|| panic!("a section that unwinds"));
            }));
            assert!(unwound.is_err(), "CONTROL: the section unwound");
            assert!(!set.holds_current(), "the owner's place let go of");
            set.within(|| {
                scope(|scope| {
                    scope.spawn(|| {
                        let unwound =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                set.within(|| panic!("a section beside the owner that unwinds"));
                            }));
                        assert!(unwound.is_err(), "CONTROL: the section unwound");
                        assert!(!set.holds_current(), "its link taken out");
                    });
                });
                assert!(
                    set.others.with(|others| others.0.is_null()),
                    "the list is empty"
                );
            });
        });
    }
}
