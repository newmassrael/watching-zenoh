// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The 64-bit atomic word of every target: the core's own where the target has one, and where it
//! has none (`thumbv7m`, `thumbv7em`, `thumbv6m`) a word every access of which is one critical
//! section of the image's (`critical_section::with`), bounded by that one load, store or
//! read-modify-write.
//!
//! portable-atomic's word is not that on a core that has a 32-bit compare-and-swap: there it is a
//! sequence lock picked from a static table of them by the word's address (its `fallback`, whose
//! table of 67 padded locks is 2,144 bytes of RAM on a Cortex-M3), and its `critical-section`
//! feature reaches only a core with no compare-and-swap at all. A session's words are few and each
//! access of them is short, so the section a build already links costs no table.
//!
//! A section orders the accesses as the strongest order does (each implementation's enter
//! acquires and its exit releases, `critical-section`'s contract), so the orders the methods take
//! are the core's signature and nothing more there.

use core::sync::atomic::Ordering;

/// A `u64` written through a shared reference by any context of the program: `core`'s
/// `AtomicU64` where the target has a 64-bit atomic, one critical section an access where it has
/// none. The operations are those of `core`'s word that the crates use, under its names.
#[repr(transparent)]
pub struct AtomicU64(Word);

#[cfg(target_has_atomic = "64")]
type Word = core::sync::atomic::AtomicU64;
#[cfg(not(target_has_atomic = "64"))]
type Word = sectioned::Sectioned;

impl AtomicU64 {
    /// A word holding `value`.
    pub const fn new(value: u64) -> Self {
        Self(Word::new(value))
    }

    /// The value, read with `order`.
    #[inline]
    pub fn load(&self, order: Ordering) -> u64 {
        self.0.load(order)
    }

    /// Write `value` with `order`.
    #[inline]
    pub fn store(&self, value: u64, order: Ordering) {
        self.0.store(value, order);
    }

    /// Write `value`: the value it replaced.
    #[inline]
    pub fn swap(&self, value: u64, order: Ordering) -> u64 {
        self.0.swap(value, order)
    }

    /// Add `value`, wrapping: the value before.
    #[inline]
    pub fn fetch_add(&self, value: u64, order: Ordering) -> u64 {
        self.0.fetch_add(value, order)
    }

    /// Subtract `value`, wrapping: the value before.
    #[inline]
    pub fn fetch_sub(&self, value: u64, order: Ordering) -> u64 {
        self.0.fetch_sub(value, order)
    }

    /// Keep the larger of the value and `value`: the value before.
    #[inline]
    pub fn fetch_max(&self, value: u64, order: Ordering) -> u64 {
        self.0.fetch_max(value, order)
    }

    /// Write `new` where the word holds `current`: `Ok` with the value it held, or `Err` with
    /// the value it holds and nothing written.
    #[inline]
    pub fn compare_exchange(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        self.0.compare_exchange(current, new, success, failure)
    }

    /// As [`Self::compare_exchange`], and as the core's may fail where the word holds `current`.
    #[inline]
    pub fn compare_exchange_weak(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        self.0.compare_exchange_weak(current, new, success, failure)
    }

    /// As the core's `try_update`: `f` gives the next value from the one read, or `None` to leave
    /// the word as it is; `Ok` holds the value replaced and `Err` the value `f` declined.
    #[inline]
    pub fn try_update(
        &self,
        set_order: Ordering,
        fetch_order: Ordering,
        f: impl FnMut(u64) -> Option<u64>,
    ) -> Result<u64, u64> {
        self.0.try_update(set_order, fetch_order, f)
    }
}

impl Default for AtomicU64 {
    /// A word holding zero.
    fn default() -> Self {
        Self::new(0)
    }
}

impl core::fmt::Debug for AtomicU64 {
    /// The value, read with `Relaxed`, as the core's word shows itself.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&self.load(Ordering::Relaxed), f)
    }
}

/// The word of a target with no 64-bit atomic; compiled for the tests of a host too, which run
/// it under `critical-section`'s section of the host.
#[cfg(any(not(target_has_atomic = "64"), test))]
mod sectioned {
    use core::cell::UnsafeCell;
    use core::sync::atomic::Ordering;

    /// A `u64` every access of which is one critical section.
    #[repr(transparent)]
    pub(crate) struct Sectioned(UnsafeCell<u64>);

    // SAFETY: the value is reached only inside a critical section (`Self::with`), which no other
    // context of the program is inside at the same time.
    unsafe impl Sync for Sectioned {}

    impl Sectioned {
        pub(crate) const fn new(value: u64) -> Self {
            Self(UnsafeCell::new(value))
        }

        /// `f` over the value, inside one section.
        #[inline]
        fn with<R>(&self, f: impl FnOnce(&mut u64) -> R) -> R {
            critical_section::with(|_| {
                // SAFETY: the section keeps every other access of the value out while it lasts,
                // and the reference does not leave it.
                f(unsafe { &mut *self.0.get() })
            })
        }

        pub(crate) fn load(&self, _order: Ordering) -> u64 {
            self.with(|word| *word)
        }

        pub(crate) fn store(&self, value: u64, _order: Ordering) {
            self.with(|word| *word = value);
        }

        pub(crate) fn swap(&self, value: u64, _order: Ordering) -> u64 {
            self.with(|word| core::mem::replace(word, value))
        }

        pub(crate) fn fetch_add(&self, value: u64, _order: Ordering) -> u64 {
            self.with(|word| core::mem::replace(word, word.wrapping_add(value)))
        }

        pub(crate) fn fetch_sub(&self, value: u64, _order: Ordering) -> u64 {
            self.with(|word| core::mem::replace(word, word.wrapping_sub(value)))
        }

        pub(crate) fn fetch_max(&self, value: u64, _order: Ordering) -> u64 {
            self.with(|word| core::mem::replace(word, (*word).max(value)))
        }

        pub(crate) fn compare_exchange(
            &self,
            current: u64,
            new: u64,
            _success: Ordering,
            _failure: Ordering,
        ) -> Result<u64, u64> {
            self.with(|word| {
                if *word == current {
                    *word = new;
                    Ok(current)
                } else {
                    Err(*word)
                }
            })
        }

        // A section never fails where the word holds `current`.
        pub(crate) fn compare_exchange_weak(
            &self,
            current: u64,
            new: u64,
            success: Ordering,
            failure: Ordering,
        ) -> Result<u64, u64> {
            self.compare_exchange(current, new, success, failure)
        }

        // `f` is called once, inside the section, so no other access comes between its read and
        // its write.
        pub(crate) fn try_update(
            &self,
            _set_order: Ordering,
            _fetch_order: Ordering,
            mut f: impl FnMut(u64) -> Option<u64>,
        ) -> Result<u64, u64> {
            self.with(|word| match f(*word) {
                Some(next) => Ok(core::mem::replace(word, next)),
                None => Err(*word),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sectioned::Sectioned;
    use core::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, SeqCst};

    // One round of every operation, over the word of a type, the values each answers.
    macro_rules! round {
        ($word:ty) => {{
            let word = <$word>::new(u64::MAX);
            let mut seen = [0u64; 13];
            seen[0] = word.fetch_add(2, SeqCst);
            seen[1] = word.load(Acquire);
            seen[2] = word.fetch_sub(3, AcqRel);
            seen[3] = word.load(Relaxed);
            seen[4] = word.swap(7, SeqCst);
            seen[5] = word.fetch_max(5, SeqCst);
            seen[6] = word.fetch_max(9, SeqCst);
            seen[7] = word
                .compare_exchange(8, 1, SeqCst, Relaxed)
                .unwrap_or_else(|held| held);
            seen[8] = word.compare_exchange(9, 4, SeqCst, Relaxed).unwrap_or(0);
            seen[9] = word
                .try_update(SeqCst, Relaxed, |value| value.checked_mul(3))
                .unwrap_or(0);
            seen[10] = word
                .try_update(SeqCst, Relaxed, |_| None)
                .unwrap_or_else(|held| held);
            word.store(11, Relaxed);
            seen[11] = word.load(Relaxed);
            seen[12] = loop {
                if let Ok(was) = word.compare_exchange_weak(11, 6, SeqCst, Relaxed) {
                    break was + word.load(Relaxed);
                }
            };
            seen
        }};
    }

    /// The word of a core with no 64-bit atomic answers every operation as the core's word does:
    /// it wraps, keeps the larger, writes on a compare that holds and on an update that gives a
    /// value, and on neither else. Turned red by an operation of it that answers the value after its
    /// write (`Sectioned::fetch_add` returning the sum), or a compare that writes where the word
    /// does not hold the value.
    #[test]
    fn a_sectioned_word_answers_as_the_cores() {
        let cores = round!(core::sync::atomic::AtomicU64);
        assert_eq!(round!(Sectioned), cores);
        assert_eq!(round!(super::AtomicU64), cores);
        assert_eq!(
            cores,
            [
                u64::MAX,
                1,
                1,
                u64::MAX - 1,
                u64::MAX - 1,
                7,
                7,
                9,
                9,
                4,
                12,
                11,
                17
            ]
        );
        assert_eq!(super::AtomicU64::default().load(Relaxed), 0);
    }

    /// The word shows its value, as the core's does. Turned red by a word that shows anything
    /// else (`Debug` for `AtomicU64`).
    #[test]
    fn a_word_shows_its_value() {
        use core::fmt::Write;
        struct Text([u8; 8], usize);
        impl Write for Text {
            fn write_str(&mut self, text: &str) -> core::fmt::Result {
                let end = self.1 + text.len();
                self.0
                    .get_mut(self.1..end)
                    .ok_or(core::fmt::Error)?
                    .copy_from_slice(text.as_bytes());
                self.1 = end;
                Ok(())
            }
        }
        let mut text = Text([0; 8], 0);
        write!(text, "{:?}", super::AtomicU64::new(37)).expect("two digits fit");
        assert_eq!(&text.0[..text.1], b"37");
    }
}
