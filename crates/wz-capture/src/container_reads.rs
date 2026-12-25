// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! THE BYTES OF A CONTAINER ITS WALKS WENT OVER, counted for a test.
//!
//! Every loop over a container's records or blocks notes each one it passes,
//! whole: the two format cursors and the metadata scan. A walk that reads only
//! a record's header still notes the record, because what is counted is how far
//! into the container a call goes and not how many bytes it copies.

use core::cell::Cell;

std::thread_local! {
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

/// A walk passed a record or block of `bytes` bytes.
pub(crate) fn note(bytes: usize) {
    BYTES.with(|count| count.set(count.get() + bytes));
}

/// What `read` answers, and how many bytes of containers it went over. Under the
/// features its tests are.
#[cfg(all(feature = "dissect", feature = "network-codecs"))]
pub(crate) fn during<T>(read: impl FnOnce() -> T) -> (T, usize) {
    let before = BYTES.with(Cell::get);
    let answer = read();
    (answer, BYTES.with(Cell::get) - before)
}
