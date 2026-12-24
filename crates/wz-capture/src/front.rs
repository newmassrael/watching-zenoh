// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How far a walk reads into a row whose payload it shows the start of.

use wz_session_core::unit_front::Reach;

/// A row read for the first `keep` bytes of the payload it ends in, and for all
/// that stands in front of it.
pub(crate) fn reach(keep: usize) -> Reach {
    #[cfg(test)]
    if let Some(head) = small_heads::HEAD.with(core::cell::Cell::get) {
        return Reach { keep, head };
    }
    Reach::keeping(keep)
}

/// A walk of small messages that cuts them as a walk of large ones cuts those.
#[cfg(test)]
pub(crate) mod small_heads {
    use core::cell::Cell;

    std::thread_local! {
        pub(super) static HEAD: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// What `read` answers where a row is read `head` bytes in and no further
    /// than it must be.
    pub(crate) fn with_head<T>(head: usize, read: impl FnOnce() -> T) -> T {
        struct Restore(Option<usize>);
        impl Drop for Restore {
            fn drop(&mut self) {
                HEAD.with(|h| h.set(self.0));
            }
        }
        let _restore = Restore(HEAD.with(|h| h.replace(Some(head))));
        read()
    }
}
