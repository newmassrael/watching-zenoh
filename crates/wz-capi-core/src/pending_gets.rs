// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many gets of each kind a session holds pending at once, where the ABI it is opened through
//! bounds them: zenoh-pico refuses a pending query it has no room to register
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`), and so does a liveliness
//! get (`vendor/zenoh-pico/src/net/liveliness.c` @
//! `_z_liveliness_pending_query_t *pq = _z_unsafe_liveliness_register_pending_query(zn);`). The
//! bound is the session's limit within the build's value of it, the number the cooperative engine
//! lays its tables of pending gets out by, so both engines refuse the same get: a get past it is
//! refused before anything is asked, its callback let go of within the call. zenoh's API states
//! no bound ([`PendingGetBounds::UNBOUNDED`]).

#[cfg(any(feature = "query", feature = "liveliness-get"))]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(any(feature = "query", feature = "liveliness-get"))]
use std::sync::Arc;

use wz_session_core::limit_binding::{Quota, UnlentRows};
use wz_session_core::limits::SessionLimits;

/// The most gets of each kind a session holds pending at once, as the ABI it is opened through
/// states them (`crate::drive::OpenStance::pending_gets`); `None` holds no bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingGetBounds {
    /// Queries (`MAX_PENDING_QUERIES`).
    pub queries: Option<usize>,
    /// Liveliness snapshots (`MAX_PENDING_LIVELINESS_GETS`).
    pub liveliness_gets: Option<usize>,
}

impl PendingGetBounds {
    /// No bound of either kind: zenoh's API, whose gets the heap holds.
    pub const UNBOUNDED: Self = Self {
        queries: None,
        liveliness_gets: None,
    };

    /// The bounds `limits` states, each within the build's value of its limit, as the cooperative
    /// engine lays its tables of pending gets out by them: a limit of no bound of its own is held
    /// to the build's value.
    pub fn of_limits(limits: &SessionLimits) -> Self {
        Self {
            queries: within::<{ wz_session_core::caps::MAX_PENDING_QUERIES }>(
                limits.max_pending_queries(),
            ),
            liveliness_gets: within::<{ wz_session_core::caps::MAX_PENDING_LIVELINESS_GETS }>(
                limits.max_pending_liveliness_gets(),
            ),
        }
    }
}

/// `value`, the limit the session's creator resolved, within `CEILING`, the build's value of
/// the limit, which sizes the table of pending gets of the cooperative engine and of a library
/// whose objects lie in the pools: the build sizes the storage and the snapshot chooses within it.
const fn within<const CEILING: usize>(value: Quota) -> Option<usize> {
    match value.lent_under(Quota::at_most(CEILING)) {
        Ok(most) => Some(most),
        // A value over the build's is refused where it is selected; the build's still bounds it.
        Err(UnlentRows::OverCeiling { ceiling, .. }) => Some(ceiling),
        Err(UnlentRows::NoCeiling) => None,
    }
}

/// The gets of one kind a session holds pending, and the most it holds.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
pub(crate) struct PendingGets {
    most: Option<usize>,
    held: AtomicUsize,
}

#[cfg(any(feature = "query", feature = "liveliness-get"))]
impl PendingGets {
    /// None held yet, at most `most`.
    pub(crate) fn new(most: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            most,
            held: AtomicUsize::new(0),
        })
    }

    /// A place among them for one get more, held until it is let go of; `None` when every place
    /// is held.
    pub(crate) fn admit(self: &Arc<Self>) -> Option<PendingPlace> {
        let Some(most) = self.most else {
            return Some(PendingPlace(None));
        };
        self.held
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |held| {
                (held < most).then_some(held + 1)
            })
            .ok()?;
        Some(PendingPlace(Some(Arc::clone(self))))
    }
}

/// One get's place among its session's pending gets of its kind ([`PendingGets::admit`]).
#[cfg(any(feature = "query", feature = "liveliness-get"))]
pub(crate) struct PendingPlace(Option<Arc<PendingGets>>);

#[cfg(any(feature = "query", feature = "liveliness-get"))]
impl Drop for PendingPlace {
    fn drop(&mut self) {
        if let Some(gets) = &self.0 {
            gets.held.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// A get's one callback held with its place among the session's pending gets, which every leg of
/// the get holds ([`crate::faces::SharedSession::face_leg`]). The callback goes first, then its
/// fan, then the place, so a get admitted to the place finds the end of the one before it handed out, as a
/// zenoh-pico pending query is freed after its drop handler ran.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
pub(crate) struct PlacedGet {
    pub(crate) callback: wz_capi_port::ReplyCallback,
    /// The fan of a get asked under a token, registered on it
    /// (`wz_capi_port::cancellation::fan_on`), let go of after the callback, so a cancel waiting
    /// on the fan returns after the callback's drop.
    pub(crate) _fan:
        Option<wz_capi_port::lodge::Strong<wz_capi_port::cancellation::CancellableFan>>,
    pub(crate) _place: PendingPlace,
}

#[cfg(any(feature = "query", feature = "liveliness-get"))]
impl crate::faces::LegCallback for PlacedGet {
    fn hand(&self, reply: &wz_session_core::reply_sink::ReplyRef<'_>) {
        self.callback.call(reply);
    }
}

#[cfg(all(test, any(feature = "query", feature = "liveliness-get")))]
mod tests {
    use super::*;

    /// A bound admits as many places as it states and no more, and a place let go of is admitted
    /// again; no bound admits any number. Turned red by an admission that takes a place past the
    /// bound, or a place let go of that is not given back.
    #[test]
    fn a_bound_admits_its_places_and_one_let_go_of_again() {
        let gets = PendingGets::new(Some(2));
        let first = gets.admit().expect("the first place");
        let second = gets.admit().expect("the second place");
        assert!(gets.admit().is_none(), "past the bound");
        drop(first);
        let third = gets.admit().expect("the place let go of, again");
        assert!(gets.admit().is_none());
        drop((second, third));

        let open = PendingGets::new(None);
        let past = wz_session_core::caps::MAX_PENDING_QUERIES + 1;
        let held: Vec<_> = (0..past).map(|_| open.admit().expect("no bound")).collect();
        assert_eq!(held.len(), past, "more than the build's bound");
    }

    /// The bounds of a session's limits are its limits within the build's values: the build's
    /// own where the limit states none of its own, the limit's where it is lower. Turned red by
    /// a bound read past the build's value, or none where the build states one.
    #[test]
    fn the_bounds_of_a_sessions_limits_are_within_the_builds() {
        assert_eq!(
            within::<16>(Quota::UNBOUNDED),
            Some(16),
            "no bound of its own"
        );
        assert_eq!(within::<16>(Quota::at_most(3)), Some(3), "a lower limit");
        assert_eq!(
            PendingGetBounds::of_limits(&SessionLimits::defaults()).queries,
            within::<{ wz_session_core::caps::MAX_PENDING_QUERIES }>(
                SessionLimits::defaults().max_pending_queries()
            )
        );
    }
}
