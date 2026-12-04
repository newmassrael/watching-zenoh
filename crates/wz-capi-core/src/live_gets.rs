// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gets a session asked for itself, each counted from its issue until its callback was let go
//! of, so the close returns after the last of them (`SessionDrive::close`: every callback
//! finished). The close ends every get it reaches first; what is left is a call or an end running
//! on a thread the session does not drive, which a C program may otherwise outlive with the
//! context it frees after `z_close`. A get an owner asked (a querier's, an advanced subscriber's)
//! is its owner's to join (`SessionEngine::cancel_gets_of`), as zenoh-pico's close does not wait
//! for it either, and is not counted here.

use std::sync::{Arc, Condvar, Mutex, PoisonError};

#[cfg(any(feature = "query", feature = "liveliness-get"))]
use wz_capi_port::ReplyCallback;

/// How many of the session's own gets still hold their callback.
#[derive(Default)]
pub(crate) struct LiveGets {
    held: Mutex<usize>,
    none_held: Condvar,
}

impl LiveGets {
    /// `callback`, counted here until it is let go of, after its own drop ran, when it is the
    /// session's own (no owner); an owner's as it is.
    #[cfg(any(feature = "query", feature = "liveliness-get"))]
    pub(crate) fn counted(self: &Arc<Self>, callback: ReplyCallback) -> ReplyCallback {
        if callback.owner().is_some() {
            return callback;
        }
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        let held = Counted {
            callback,
            _live: Live(Arc::clone(self)),
        };
        // The whole of `held` is moved into the callback, and goes with it: a closure that named
        // the field alone would capture the field alone, and the count would go here.
        ReplyCallback::shared(move |reply| {
            let held = &held;
            held.callback.call(reply);
        })
    }

    /// Return once no get counted here holds its callback.
    pub(crate) fn join(&self) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        while *held != 0 {
            held = self
                .none_held
                .wait(held)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// A get's count, let go of after its callback (`Counted`'s field order).
#[cfg(any(feature = "query", feature = "liveliness-get"))]
struct Live(Arc<LiveGets>);

#[cfg(any(feature = "query", feature = "liveliness-get"))]
impl Drop for Live {
    fn drop(&mut self) {
        let mut held = self.0.held.lock().unwrap_or_else(PoisonError::into_inner);
        *held -= 1;
        if *held == 0 {
            self.0.none_held.notify_all();
        }
    }
}

/// A session's own get as its callback holds it: the callback, whose drop is the get's end, then
/// its count.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
struct Counted {
    callback: ReplyCallback,
    _live: Live,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A join returns at once with nothing counted, and after the last counted callback was let
    /// go of, its drop over by then; an owner's get is not counted. Turned red by a count let go
    /// of before the callback's drop (`Counted`'s field order), or one that counts an owner's get.
    #[cfg(feature = "query")]
    #[test]
    fn a_join_returns_after_the_last_counted_callback_was_let_go_of() {
        struct Ends(Arc<AtomicBool>);
        impl Drop for Ends {
            fn drop(&mut self) {
                std::thread::sleep(std::time::Duration::from_millis(50));
                self.0.store(true, Ordering::SeqCst);
            }
        }
        unsafe fn no_reply(
            _owner: *mut core::ffi::c_void,
            _reply: &dyn wz_session_core::reply_sink::ReplyView,
        ) {
        }
        unsafe fn no_end(_owner: *mut core::ffi::c_void, _tag: u64) {}

        let live = Arc::new(LiveGets::default());
        live.join();
        let over = Arc::new(AtomicBool::new(false));
        let ends = Ends(Arc::clone(&over));
        let counted = live.counted(ReplyCallback::shared(move |_| {
            let _ = &ends;
        }));
        let owner = 7u8;
        // SAFETY: neither function reads the owner.
        let owned = live.counted(unsafe {
            ReplyCallback::of_owner(
                no_reply,
                core::ptr::from_ref(&owner).cast_mut().cast(),
                1,
                no_end,
            )
        });
        assert_eq!(
            *live.held.lock().unwrap(),
            1,
            "the owner's get is not counted"
        );
        let letting_go = std::thread::spawn(move || drop(counted));
        live.join();
        assert!(
            over.load(Ordering::SeqCst),
            "the callback's drop was over before the join returned"
        );
        letting_go.join().expect("the drop returns");
        drop(owned);
    }
}
