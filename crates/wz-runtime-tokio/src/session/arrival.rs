// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session a message arrived on, for a row of an application half the faces of one node share:
//! the row was registered through one session, and is reached from every face, so what it owes the
//! face a message came over (a query's replies, a held query's `Final`) is decided by the session
//! whose dispatch offers the message, and not by the one the row was registered through.
//!
//! Kept for the span of a closure, on this thread, as a type and an address: the sessions are
//! generic, and a sink reads the arrival only as the type it was made for.

use core::any::TypeId;
use core::cell::Cell;

type Arrival = Option<(TypeId, *const ())>;

std::thread_local! {
    static ARRIVAL: Cell<Arrival> = const { Cell::new(None) };
}

/// Restores the arrival of the span this one is nested in, unwinding included.
struct Restore(Arrival);

impl Drop for Restore {
    fn drop(&mut self) {
        ARRIVAL.with(|arrival| arrival.set(self.0));
    }
}

/// Run `f` with `session` as the session messages arrive on, on this thread, for the call.
pub(super) fn arriving<S: 'static, U>(session: &S, f: impl FnOnce() -> U) -> U {
    within(
        Some((TypeId::of::<S>(), core::ptr::from_ref(session).cast::<()>())),
        f,
    )
}

/// Run `f` with no session as the one messages arrive on: a handler of the session's own query
/// run inside another's span (a drain its call made) does not read that span's face as its own.
#[cfg(feature = "query-queryable")]
pub(super) fn apart<U>(f: impl FnOnce() -> U) -> U {
    within(None, f)
}

fn within<U>(entered: Arrival, f: impl FnOnce() -> U) -> U {
    let _restore = Restore(ARRIVAL.with(|arrival| arrival.replace(entered)));
    f()
}

/// `f` handed the session messages arrive on on this thread, when a span of [`arriving`] is open
/// and its session is an `S`.
#[cfg(feature = "query-queryable")]
pub(super) fn arrival<S: 'static, U>(f: impl FnOnce(&S) -> U) -> Option<U> {
    let (ty, at) = ARRIVAL.with(Cell::get)?;
    if ty != TypeId::of::<S>() {
        return None;
    }
    // SAFETY: the address was stored by `arriving`, from a reference to an `S` (the type id
    // says so) that outlives the call of `arriving`'s closure, and it is taken out of the cell
    // when that call returns or unwinds (`Restore`). A read while the cell holds it is inside
    // that call, so the reference is live; it is lent only for `f`.
    Some(f(unsafe { &*at.cast::<S>() }))
}

#[cfg(all(test, feature = "query-queryable"))]
mod tests {
    use super::*;

    /// A span names its session while it runs, an inner span its own and then the outer one
    /// again, and a reader of another type finds none. Red on a `Restore` that clears the cell
    /// in place of restoring the outer span, or an `arrival` that does not check the type.
    #[test]
    fn a_span_names_its_session_and_restores_the_outer_one() {
        let outer = 7_u32;
        let inner = 9_u32;
        assert_eq!(arrival(|at: &u32| *at), None);
        arriving(&outer, || {
            assert_eq!(arrival(|at: &u32| *at), Some(7));
            assert_eq!(arrival(|at: &u64| *at), None, "another type finds none");
            arriving(&inner, || assert_eq!(arrival(|at: &u32| *at), Some(9)));
            assert_eq!(arrival(|at: &u32| *at), Some(7));
            apart(|| assert_eq!(arrival(|at: &u32| *at), None, "a span apart names none"));
            assert_eq!(arrival(|at: &u32| *at), Some(7));
        });
        assert_eq!(arrival(|at: &u32| *at), None);
    }
}
