// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Words of the calling thread's own, for a library without `std`: the host's thread-local places
//! (`TlsAlloc`, `pthread_key_create`), each of one word. In a build of one thread they are the
//! words themselves, as every call of the library comes from one thread at a time.
//!
//! Nothing of this crate's allocates for them. A host may take memory of its own the first time a
//! thread writes a place past its first few dozen, and answers where it has none.

use core::sync::atomic::{AtomicUsize, Ordering};

/// `N` words each thread has of its own, all zero until it writes them, made as a `static`.
///
/// The host's places are made at the first write, by whichever thread makes it, and stay until
/// [`Self::let_go`]: a value that is never written costs its own bytes alone.
pub struct ThreadWords<const N: usize> {
    /// The number of each word's place and one more, 0 for none made yet; in a build of one thread
    /// the word itself.
    places: [AtomicUsize; N],
}

impl<const N: usize> ThreadWords<N> {
    /// Words no thread wrote.
    pub const fn new() -> Self {
        #[expect(
            clippy::declare_interior_mutable_const,
            reason = "the array's initial value, copied into each place and read as no static"
        )]
        const NONE: AtomicUsize = AtomicUsize::new(0);
        Self { places: [NONE; N] }
    }

    /// The calling thread's words: all zero where it wrote none.
    pub fn read(&self) -> [usize; N] {
        self.places.each_ref().map(word_in)
    }

    /// Write the calling thread's words: `false` where the host gave no place for one, and then
    /// they read all zero.
    pub fn write(&self, words: [usize; N]) -> bool {
        let written = self
            .places
            .iter()
            .zip(words)
            .all(|(place, word)| set_word_in(place, word));
        if !written {
            for place in &self.places {
                clear_word_in(place);
            }
        }
        written
    }

    /// Give the host its places back, every thread's words with them, which then read zero.
    ///
    /// # Safety
    /// No thread reads or writes these words meanwhile.
    pub unsafe fn let_go(&self) {
        for place in &self.places {
            let made = place.swap(0, Ordering::AcqRel);
            #[cfg(not(feature = "one-thread"))]
            if let Some(at) = made.checked_sub(1) {
                // SAFETY: a place this value made, given back once, which no thread reads after
                // (the caller's contract).
                unsafe { crate::host::free_thread_place(at) };
            }
            #[cfg(feature = "one-thread")]
            let _ = made;
        }
    }
}

impl<const N: usize> Default for ThreadWords<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "one-thread")]
fn word_in(place: &AtomicUsize) -> usize {
    place.load(Ordering::Relaxed)
}

#[cfg(feature = "one-thread")]
fn set_word_in(place: &AtomicUsize, word: usize) -> bool {
    place.store(word, Ordering::Relaxed);
    true
}

#[cfg(feature = "one-thread")]
fn clear_word_in(place: &AtomicUsize) {
    place.store(0, Ordering::Relaxed);
}

#[cfg(not(feature = "one-thread"))]
fn word_in(place: &AtomicUsize) -> usize {
    match place.load(Ordering::Acquire).checked_sub(1) {
        // SAFETY: a place the host made (`place_of`), not yet given back (`ThreadWords::let_go`).
        Some(at) => unsafe { crate::host::thread_word(at) },
        None => 0,
    }
}

#[cfg(not(feature = "one-thread"))]
fn set_word_in(place: &AtomicUsize, word: usize) -> bool {
    // SAFETY: as in `word_in`.
    place_of(place).is_some_and(|at| unsafe { crate::host::set_thread_word(at, word) })
}

#[cfg(not(feature = "one-thread"))]
fn clear_word_in(place: &AtomicUsize) {
    if let Some(at) = place.load(Ordering::Acquire).checked_sub(1) {
        // SAFETY: as in `word_in`. A thread that has no word here reads zero already.
        let _ = unsafe { crate::host::set_thread_word(at, 0) };
    }
}

/// The host's place of `place`, made by this call where none is: `None` where the host has none to
/// give. Of two threads that make it at once the second gives its own back.
#[cfg(not(feature = "one-thread"))]
fn place_of(place: &AtomicUsize) -> Option<usize> {
    if let Some(at) = place.load(Ordering::Acquire).checked_sub(1) {
        return Some(at);
    }
    let at = crate::host::make_thread_place()?;
    // A place's number is an index of the host's, far below the last word.
    match place.compare_exchange(0, at.wrapping_add(1), Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Some(at),
        Err(first) => {
            // SAFETY: made above and told to no other thread.
            unsafe { crate::host::free_thread_place(at) };
            first.checked_sub(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ThreadWords;

    /// A thread reads zeros before it writes, then what it wrote last, and zeros again once the
    /// places are given back; they are made anew after. Turned red by a word written to another's
    /// place, or a place given back and still named.
    #[test]
    fn a_thread_reads_back_the_words_it_wrote_last() {
        static WORDS: ThreadWords<3> = ThreadWords::new();
        assert_eq!(WORDS.read(), [0; 3]);
        assert!(WORDS.write([1, usize::MAX, 0]));
        assert_eq!(WORDS.read(), [1, usize::MAX, 0]);
        assert!(WORDS.write([0, 7, 9]));
        assert_eq!(WORDS.read(), [0, 7, 9]);
        // SAFETY: this test's thread alone reaches the words.
        unsafe { WORDS.let_go() };
        assert_eq!(WORDS.read(), [0; 3]);
        assert!(WORDS.write([4, 5, 6]));
        assert_eq!(WORDS.read(), [4, 5, 6]);
        // SAFETY: as above.
        unsafe { WORDS.let_go() };
    }

    /// Threads that write at once each read back their own words and none of another's. Turned red
    /// by words every thread shares, or by two places made for one word, whose loser's thread
    /// reads zero.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn threads_that_write_at_once_read_their_own_words() {
        extern crate std;
        const THREADS: usize = 8;
        static WORDS: ThreadWords<2> = ThreadWords::new();
        let written = std::sync::Barrier::new(THREADS);
        std::thread::scope(|scope| {
            for of in 1..=THREADS {
                let written = &written;
                scope.spawn(move || {
                    assert_eq!(WORDS.read(), [0; 2], "a new thread wrote none");
                    written.wait();
                    assert!(WORDS.write([of, of * 100]));
                    written.wait();
                    assert_eq!(WORDS.read(), [of, of * 100]);
                });
            }
        });
        assert_eq!(WORDS.read(), [0; 2], "the test's own thread wrote none");
        // SAFETY: every thread that reached the words has ended but this one.
        unsafe { WORDS.let_go() };
    }
}
