// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The words of this crate's own synchronisations: what its locks, its condition variable, its
//! parker and its cells made once are kept in.
//!
//! In every build but one with the model checker (`model`) these are `core`'s own atomics. With
//! the model each is `core`'s in a wrapper of the same layout that tells the model's memory order
//! of each access a thread of a run makes, so a lock orders what the orderings of its own word
//! order and no more. They differ from the atomics of `crate::atomic` in two ways. An access is no
//! point where another thread may run: the synchronisation makes its point itself, once for each
//! step of it another thread can see, so a search is not multiplied by the accesses within one.
//! And a load reads the latest store: a lock judges its word by an exchange alone, and a stale
//! read of it between two is one the exchange after it corrects. The one that is not corrected, a
//! try whose exchange fails on a hold already let go of, its lock asks for
//! ([`AtomicU32::reads_stale`]).

#[cfg(not(feature = "model"))]
pub(crate) use core::sync::atomic::{AtomicBool, AtomicU32};

#[cfg(feature = "model")]
pub(crate) use modelled::{AtomicBool, AtomicU32};

#[cfg(feature = "model")]
mod modelled {
    use core::sync::atomic::Ordering;

    use crate::model;

    macro_rules! word {
        ($name:ident, $value:ty) => {
            #[doc = concat!("`core::sync::atomic::", stringify!($name), "`, whose accesses the model's memory order is told of.")]
            #[repr(transparent)]
            pub(crate) struct $name(core::sync::atomic::$name);

            impl $name {
                pub(crate) const fn new(value: $value) -> Self {
                    Self(core::sync::atomic::$name::new(value))
                }

                fn location(&self) -> usize {
                    core::ptr::from_ref(self) as usize
                }

                pub(crate) fn load(&self, order: Ordering) -> $value {
                    let read = self.0.load(order);
                    model::word_read(self.location(), read.into(), order);
                    read
                }
            }

            impl Drop for $name {
                /// What the word released goes with it, so a word made later at its address
                /// starts with none.
                fn drop(&mut self) {
                    model::atomic_forget(self.location());
                }
            }
        };
    }

    word!(AtomicBool, bool);
    word!(AtomicU32, u32);

    impl AtomicBool {
        pub(crate) fn store(&self, value: bool, order: Ordering) {
            let old = self.0.load(Ordering::Relaxed);
            self.0.store(value, order);
            model::word_written(self.location(), old.into(), value.into(), order);
        }

        pub(crate) fn get_mut(&mut self) -> &mut bool {
            self.0.get_mut()
        }
    }

    impl AtomicU32 {
        /// A lock's word as a test puts it.
        #[cfg(test)]
        pub(crate) fn store(&self, value: u32, order: Ordering) {
            self.0.store(value, order);
        }

        /// The word as the host waits on it and wakes it.
        pub(crate) const fn host(&self) -> &core::sync::atomic::AtomicU32 {
            &self.0
        }

        /// Whether an exchange that fails reads a value of the word, one `of` names, that its
        /// latest store has replaced: false on a thread of no run.
        pub(crate) fn reads_stale(&self, of: impl Fn(u32) -> bool) -> bool {
            let latest = self.0.load(Ordering::Relaxed);
            model::word_read_stale(self.location(), latest.into(), |value| {
                u32::try_from(value).is_ok_and(&of)
            })
        }

        /// Take a lock's word from `free` to `held`: whether it was free. A thread of a run takes
        /// one that a thread outside the run holds once it is free, its wait for that no step of
        /// the schedule. The taker is in the lock from here to its [`Self::leave_lock`], whether it
        /// took it or goes on to wait for it.
        pub(crate) fn take_lock(&self, free: u32, held: u32) -> bool {
            if !model::enter_lock(self.location()) {
                return self
                    .compare_exchange(free, held, Ordering::Acquire, Ordering::Relaxed)
                    .is_ok();
            }
            while self
                .0
                .compare_exchange(free, held, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
            {
                model::nap(self.location());
            }
            let _ = self.exchanged(free, held, Ordering::Acquire);
            true
        }

        /// The calling thread takes the lock of this word, if it takes it, by an exchange of its
        /// own, and is in it from here to its [`Self::leave_lock`].
        pub(crate) fn enter_lock(&self) {
            let _ = model::enter_lock(self.location());
        }

        /// The calling thread let go of the lock of this word, or gave up its take.
        pub(crate) fn leave_lock(&self) {
            model::leave_lock(self.location());
        }

        /// The exchange of a thread that waits for the lock of this word and marks it so, or takes
        /// it. One of a thread outside a run that has the lock marks nothing and answers, a while
        /// later, the word as it is then.
        pub(crate) fn mark_lock(
            &self,
            current: u32,
            new: u32,
            success: Ordering,
        ) -> Result<u32, u32> {
            let exchange = || self.compare_exchange(current, new, success, Ordering::Relaxed);
            model::mark_lock(self.location(), exchange).unwrap_or_else(|| {
                model::nap(self.location());
                Err(self.0.load(Ordering::Relaxed))
            })
        }

        /// The model's part of a read-modify-write that read `read` and wrote `written`.
        fn exchanged(&self, read: u32, written: u32, order: Ordering) -> u32 {
            model::word_exchanged(self.location(), read.into(), written.into(), order);
            read
        }

        pub(crate) fn swap(&self, value: u32, order: Ordering) -> u32 {
            self.exchanged(self.0.swap(value, order), value, order)
        }

        pub(crate) fn fetch_add(&self, value: u32, order: Ordering) -> u32 {
            let read = self.0.fetch_add(value, order);
            self.exchanged(read, read.wrapping_add(value), order)
        }

        pub(crate) fn fetch_sub(&self, value: u32, order: Ordering) -> u32 {
            let read = self.0.fetch_sub(value, order);
            self.exchanged(read, read.wrapping_sub(value), order)
        }

        pub(crate) fn fetch_or(&self, value: u32, order: Ordering) -> u32 {
            let read = self.0.fetch_or(value, order);
            self.exchanged(read, read | value, order)
        }

        pub(crate) fn compare_exchange(
            &self,
            current: u32,
            new: u32,
            success: Ordering,
            failure: Ordering,
        ) -> Result<u32, u32> {
            let read = self.0.compare_exchange(current, new, success, failure);
            match read {
                Ok(read) => {
                    let _ = self.exchanged(read, new, success);
                }
                Err(read) => model::word_read(self.location(), read.into(), failure),
            }
            read
        }

        /// As the strong one: a run that replays a schedule must not fail where the one it replays
        /// did not.
        pub(crate) fn compare_exchange_weak(
            &self,
            current: u32,
            new: u32,
            success: Ordering,
            failure: Ordering,
        ) -> Result<u32, u32> {
            self.compare_exchange(current, new, success, failure)
        }
    }
}
