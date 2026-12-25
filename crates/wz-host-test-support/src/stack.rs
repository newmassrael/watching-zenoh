// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a value moved out of a frame brings with it: a room of the value nothing wrote holds what
//! the stack held there. A test paints the stack before the making it reads, and a painted byte in
//! what was made is one no maker wrote.

/// What each byte of a painted stack holds ([`paint`]).
pub const PAINT: u8 = 0xa5;

/// How far below the caller's frame [`paint`] writes: more than any making read this way uses, and
/// well inside the stack a test's thread has.
const PAINTED: usize = 256 * 1024;

/// Write [`PAINT`] over the stack the caller's next call runs on.
// A frame of its own, which ends where that call's begins.
#[inline(never)]
pub fn paint() {
    core::hint::black_box(&mut [PAINT; PAINTED]);
}
