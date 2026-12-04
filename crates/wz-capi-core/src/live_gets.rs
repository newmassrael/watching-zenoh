// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gets a session asked for itself, each counted from its issue until its callback was let go
//! of, which its close ends and then joins, as the cooperative engine's close does: every such
//! get that still stands is ended at the close, its end handed out then, a get a query the program
//! keeps holds open among them, and the close returns once no call or end of one runs on another
//! thread (`SessionDrive::close`: every callback finished), so a C program may free what a
//! callback reads once `z_close` returns. A get an owner asked (a querier's, an advanced
//! subscriber's) is its owner's to end and join (`SessionEngine::cancel_gets_of`), as zenoh-pico's
//! close leaves it, and is not counted here.

use std::sync::{Condvar, Mutex, PoisonError};

#[cfg(any(feature = "query", feature = "liveliness-get"))]
use std::sync::{Arc, Weak};
#[cfg(any(feature = "query", feature = "liveliness-get"))]
use wz_capi_port::ReplyCallback;
#[cfg(any(feature = "query", feature = "liveliness-get"))]
use wz_session_core::reply_sink::ReplyView;

/// The session's own gets that still hold their callback: how many, and each, held weakly, which
/// the close ends.
#[derive(Default)]
pub(crate) struct LiveGets {
    held: Mutex<usize>,
    none_held: Condvar,
    #[cfg(any(feature = "query", feature = "liveliness-get"))]
    gets: Mutex<Vec<Weak<Get>>>,
}

impl LiveGets {
    /// `callback`, as the session's own get (no owner) is handed to its legs: counted here until it
    /// is let go of, after its own drop ran, and ended by [`Self::end_all`]; an owner's as it is.
    #[cfg(any(feature = "query", feature = "liveliness-get"))]
    pub(crate) fn counted(self: &Arc<Self>, callback: ReplyCallback) -> ReplyCallback {
        if callback.owner().is_some() {
            return callback;
        }
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        let get = Arc::new(Get(Mutex::new(Some(Arc::new(Counted {
            callback,
            _live: Live(Arc::clone(self)),
        })))));
        {
            let mut gets = self.gets.lock().unwrap_or_else(PoisonError::into_inner);
            gets.retain(|get| get.strong_count() != 0);
            gets.push(Arc::downgrade(&get));
        }
        ReplyCallback::shared(move |reply| get.call(reply))
    }

    /// End every get counted here that still stands: its callback let go of now, so its end is
    /// handed out on the calling thread, or, where a call of it runs, as that call returns. What
    /// still holds the get (a leg a query the program keeps answers) reaches nothing after, and
    /// lets nothing go a second time.
    #[cfg(any(feature = "query", feature = "liveliness-get"))]
    pub(crate) fn end_all(&self) {
        let gets = core::mem::take(&mut *self.gets.lock().unwrap_or_else(PoisonError::into_inner));
        for get in gets {
            let Some(get) = get.upgrade() else {
                continue;
            };
            // Taken under the get's lock and let go of after it: the end runs the program's drop.
            let taken = get.0.lock().unwrap_or_else(PoisonError::into_inner).take();
            drop(taken);
        }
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

/// A session's own get as its legs hold it: its callback until the get is ended, each call
/// holding it for the call's length, so the end lets it go after the last call running.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
struct Get(Mutex<Option<Arc<Counted>>>);

#[cfg(any(feature = "query", feature = "liveliness-get"))]
impl Get {
    /// Hand `reply` to the get's callback, outside the get's lock; nothing once it was ended.
    fn call(&self, reply: &dyn ReplyView) {
        let held = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(held) = held {
            held.callback.call(reply);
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

/// A session's own get's callback and its count: the callback, whose drop is the get's end, then
/// the count.
#[cfg(any(feature = "query", feature = "liveliness-get"))]
struct Counted {
    callback: ReplyCallback,
    _live: Live,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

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

    /// The close's end of the session's own gets lets each callback go at once, though a leg
    /// still holds the get (as one a kept query answers does): its end is handed out once, a reply
    /// after it reaches nothing, the join returns at once, and the leg's own let-go later ends
    /// nothing more. Turned red by an end that leaves the callback to the leg (`Self::end_all`
    /// taking nothing), or a get that calls its callback after its end.
    #[cfg(feature = "query")]
    #[test]
    fn the_end_of_the_sessions_gets_lets_go_of_a_callback_a_leg_still_holds() {
        use std::sync::atomic::AtomicUsize;

        struct Ends(Arc<AtomicUsize>);
        impl Drop for Ends {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        struct NoReply;
        impl ReplyView for NoReply {
            fn rid(&self) -> wz_session_core::wire_id::RequestId {
                1
            }
            fn keyexpr(&self) -> &str {
                "demo/end"
            }
            fn kind(&self) -> wz_session_core::reply_sink::ReplyKind {
                wz_session_core::reply_sink::ReplyKind::Put
            }
            fn payload(&self) -> &[u8] {
                b""
            }
            fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
                None
            }
        }

        let live = Arc::new(LiveGets::default());
        let (ends, calls) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (end, called) = (Ends(Arc::clone(&ends)), Arc::clone(&calls));
        let leg = live.counted(ReplyCallback::shared(move |_| {
            let _ = &end;
            called.fetch_add(1, Ordering::SeqCst);
        }));
        leg.call(&NoReply);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "CONTROL: a standing get is called"
        );
        live.end_all();
        assert_eq!(
            ends.load(Ordering::SeqCst),
            1,
            "the end was handed out at once"
        );
        live.join();
        leg.call(&NoReply);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "an ended get calls nothing"
        );
        drop(leg);
        assert_eq!(ends.load(Ordering::SeqCst), 1, "once");
    }
}
