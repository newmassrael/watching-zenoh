// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The callbacks an ABI hands its session, typed by the ABI (`docs/design/d3-one-call-path.md`,
//! section 6.3). A row of the session's tables holds the ABI's own callback, and a delivery calls
//! it as a function item: the one call through a pointer left is the program's own function, as in
//! zenoh-pico (`vendor/zenoh-pico/src/session/subscription.c` @
//! `sub_info->_callback(&sample, sub_info->_arg);`).

use crate::sink::SampleRef;

/// A subscriber's callback as a row of the session holds it. It is called through a shared borrow,
/// from any thread and at any depth, a call from inside itself included, and is let go of by its
/// drop, once, after its last call.
pub trait SampleCallback: Send + Sync {
    /// Hand `sample` to the callback, its timestamp shown only when `shows_timestamp`: the
    /// sample is lent as it lies, and a callback not to see its timestamp leaves it out.
    fn hand(&self, sample: &SampleRef<'_>, shows_timestamp: bool);
}

/// The callbacks one ABI hands its session: the type of each kind a row of the session holds.
/// A build instantiates its session with one set, so a callback is erased once, at the program's
/// edge, and nowhere inside the library.
pub trait AbiCallbacks: 'static {
    /// A subscriber's.
    type Sample: SampleCallback;
}
