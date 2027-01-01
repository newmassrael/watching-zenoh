// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The word by which a program's transport tells the thread that drives its session from any other,
//! with both threads played by the test's one.

use std::cell::Cell;

std::thread_local! {
    static MARK: u8 = const { 0 };
    /// Whether the thread poses to the program's transport as one that drives no session.
    static ELSEWHERE: Cell<bool> = const { Cell::new(false) };
}

/// The calling thread's word: the address of its own mark, which no other running thread shares,
/// or, while it poses as another (`elsewhere()`), a word no thread's mark is.
pub(super) fn this_thread() -> usize {
    if ELSEWHERE.with(Cell::get) {
        return usize::MAX;
    }
    MARK.with(|mark| core::ptr::from_ref(mark) as usize)
}

/// `run` as a thread that drives no session runs it: the program's transport is called by none of
/// it. The two threads of the program are one here, so a test says which goes first.
#[cfg(all(
    feature = "listen",
    any(feature = "link-facts", all(feature = "group", wz_face_places))
))]
pub(super) fn elsewhere<T>(run: impl FnOnce() -> T) -> T {
    ELSEWHERE.with(|poses| poses.set(true));
    let ran = run();
    ELSEWHERE.with(|poses| poses.set(false));
    ran
}
