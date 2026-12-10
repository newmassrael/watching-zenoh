// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `try_update` on the words this crate takes from portable-atomic.
//!
//! The standard library's compare-and-swap loop is `try_update` from rust 1.95, and its older
//! name `fetch_update` is deprecated from 1.100. portable-atomic (1.15) has the older name only.
//! A module that picks its word by the target, the core's or portable-atomic's, imports
//! [`TryUpdate`] beside portable-atomic's word under the same `cfg`, so one call reads
//! `try_update` on either word: the core's own method where the core's word is chosen, this one
//! where portable-atomic's is.

use core::sync::atomic::Ordering;

/// The standard library's `try_update`, on a word that has only the older name.
pub(crate) trait TryUpdate {
    /// The value the word holds.
    type Value;

    /// As the core's `try_update`: `f` gives the next value from the one read, or `None` to
    /// leave the word as it is; `Ok` holds the value replaced and `Err` the value `f` declined.
    fn try_update(
        &self,
        set_order: Ordering,
        fetch_order: Ordering,
        f: impl FnMut(Self::Value) -> Option<Self::Value>,
    ) -> Result<Self::Value, Self::Value>;
}

macro_rules! try_update_by_fetch_update {
    ($($word:ty => $value:ty),* $(,)?) => {$(
        impl TryUpdate for $word {
            type Value = $value;

            #[inline]
            fn try_update(
                &self,
                set_order: Ordering,
                fetch_order: Ordering,
                f: impl FnMut($value) -> Option<$value>,
            ) -> Result<$value, $value> {
                self.fetch_update(set_order, fetch_order, f)
            }
        }
    )*};
}

try_update_by_fetch_update!(
    portable_atomic::AtomicU32 => u32,
    portable_atomic::AtomicU64 => u64,
    portable_atomic::AtomicUsize => usize,
);
