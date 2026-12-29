// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The words the host keeps for each thread.

use std::sync::Barrier;

use wz_host_sync::ThreadWords;

/// Threads that write at once each read back their own words and none of another's. Turned red
/// by words every thread shares, or by two places made for one word, whose loser's thread
/// reads zero.
#[test]
fn threads_that_write_at_once_read_their_own_words() {
    const THREADS: usize = 8;
    static WORDS: ThreadWords<2> = ThreadWords::new();
    let written = Barrier::new(THREADS);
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
