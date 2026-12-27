//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here is the time a program supplies to a session in
// place of the system's clock, a wz-only door; upstream has no file of it, and none of it is
// upstream's.

//! The time a program supplies to a session in place of the system's clock (`time-base`, a
//! wz-only door): the program's read of its time (`ProgramTime`), and its word that the time
//! moved on ([`TimeBase::advanced`]). A configuration hands it to the open
//! (`Config::set_time_base`), and every timer of the session then reads it: its lease, its
//! batching window, its router's tick, the deadlines of its opens and its gets.
//!
//! The time base is the one every ABI holds (`wz_node_time::time_base`): the pico ABI's
//! `zext_time_base_*` and the zenoh-c ABI's `wz_capi_c_time_base_*` make it of a C program's
//! function pointers, and this of a Rust program's read.

use std::fmt;

use wz_node_time::time_base::TimeBaseHold;
pub use wz_node_time::time_base::{ProgramTime, TimeBaseStorage};
use zenoh_result::{zerror, ZResult};

/// A time the program supplies, which moves only when the program's does. A clone is another hold
/// of the same time base, so one may run the timers of several sessions; the program's read goes
/// when the last hold does, a session's own among them.
///
/// The session reads the time from whichever thread turns it. A wait of a session on it ends when
/// the program says its time moved on ([`Self::advanced`]), not when the host's clock does.
#[derive(Clone, PartialEq, Eq)]
pub struct TimeBase(TimeBaseHold);

impl TimeBase {
    /// A time base that reads `time`, lying in `storage`: the program's, never freed. Once the
    /// last hold of the time base went (the program's read is dropped then), `storage` may be given
    /// again; refused while a hold of the time base it holds stands.
    pub fn new(
        storage: &'static TimeBaseStorage,
        time: impl ProgramTime + 'static,
    ) -> ZResult<Self> {
        TimeBaseHold::new(storage, Box::new(time))
            .map(Self)
            .ok_or_else(|| zerror!("the storage holds a time base a hold still has").into())
    }

    /// The program's time has moved on: every wait of a session on it whose time came is ended,
    /// and the session's next turn reads the time anew.
    pub fn advanced(&self) {
        self.0.advanced();
    }

    /// The hold the session's clock and its waits read, by the engine that carries it.
    #[cfg(feature = "engine-coop")]
    pub(crate) fn hold(&self) -> &TimeBaseHold {
        &self.0
    }
}

impl fmt::Debug for TimeBase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeBase").finish_non_exhaustive()
    }
}
