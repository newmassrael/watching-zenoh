// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The notices of a host whose groups take none (`notices.rs` holds Linux's and `windows_notices.rs` Windows'): no value of them is
//! ever made, so a group asks for its interface at its beacons and its refused sends alone.

// A build whose groups have no receive half names the type and makes nothing of it.
#![allow(dead_code)]

use core::ffi::c_int;

wz_runtime_coop::with_heap_link_seams! {
    use wz_runtime_coop::session_drive::WaitOn;
}

/// See Linux's.
pub(crate) enum Notices {}

impl Notices {
    pub(crate) const WAITED_FOR: bool = false;

    wz_runtime_coop::with_heap_link_seams! {
        pub(crate) fn beside(_joined: WaitOn) -> Option<Self> {
            None
        }

        pub(crate) fn holds(&self, _joined: WaitOn) -> bool {
            match *self {}
        }

        pub(crate) fn wait_on(&self) -> Option<WaitOn> {
            match *self {}
        }
    }

    pub(crate) fn wait(&mut self, _timeout_ms: c_int) -> (bool, bool) {
        match *self {}
    }

    pub(crate) fn came(&mut self) -> bool {
        match *self {}
    }
}
