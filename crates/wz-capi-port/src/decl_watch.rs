// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sink a declaration watch is told through, as the port's ABIs hand it to an engine. What a
//! watch is told is the session core's (`wz_session_core::decl_watch`). Whether an engine watches
//! at all is the engine's ([`crate::SessionEngine::declare_decl_watch`]); one that does not
//! refuses as every declaration of the port does ([`crate::Refusal`]).

use alloc::sync::Arc;

use wz_session_core::decl_watch::DeclWatchEvent;

use crate::{CCall, CDrop, LetGo, PlainCallback};

/// What a watch is told through: one sink for the whole watch, which an engine hands every event
/// of every link to.
///
/// An engine calls it where it hands out the session's callbacks and never under a lock of its
/// own, so the sink may call back into the session. With more than one link the calls may come
/// from more than one thread; an ABI that hands the events to a program serialises them itself.
/// The engine lets go of it when the watch is undeclared or the session is closed, after any call
/// in flight has returned: its drop is the program's, and runs once.
pub enum DeclWatchSink {
    /// A closure given as plain functions over one context, held in the engine's row with no
    /// heap: a C program's as its ABI hands it over ([`Self::c`]), or a Rust function's
    /// ([`Self::raw`]), as a matching listener's ([`crate::MatchingSink::Plain`]).
    Plain(PlainCallback<DeclWatchMarshal>),
    /// A Rust program's closure, shared ([`Self::shared`]).
    Shared(Arc<dyn Fn(DeclWatchEvent<'_>) + Send + Sync>),
}

/// How a plain watch callback is called ([`PlainCallback`]), as a matching listener's
/// ([`crate::MatchingMarshal`]): with the function it holds, its context and the event, lent for
/// the call.
pub type DeclWatchMarshal =
    unsafe fn(call: CCall, context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>);

/// A watch callback given as a Rust function over its context ([`DeclWatchSink::raw`]).
type RawDeclWatchFn = unsafe fn(context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>);

/// The marshal of a watch closure given no function: it calls nothing.
fn no_decl_watch_call(_call: CCall, _context: *mut core::ffi::c_void, _event: &DeclWatchEvent<'_>) {
}

/// The marshal of a watch callback given as a Rust function ([`DeclWatchSink::raw`]).
///
/// # Safety
/// `call` is a `RawDeclWatchFn` `DeclWatchSink::raw` erased, and that constructor's contract
/// holds for this call.
unsafe fn raw_decl_watch_call(
    call: CCall,
    context: *mut core::ffi::c_void,
    event: &DeclWatchEvent<'_>,
) {
    // SAFETY: the caller's: `call` was erased from this type, and is called only as it.
    let call = unsafe { core::mem::transmute::<CCall, RawDeclWatchFn>(call) };
    // SAFETY: the caller's.
    unsafe { call(context, event) };
}

// SAFETY: a plain callback is made only by `DeclWatchSink::raw` and `DeclWatchSink::c`, whose
// callers promise what the marker traits ask of it; the shared one is `Send + Sync` itself.
unsafe impl Send for DeclWatchSink {}
// SAFETY: as `Send`.
unsafe impl Sync for DeclWatchSink {}

impl DeclWatchSink {
    /// A closure given as a Rust function: `call` with `context` for each event, and `drop` with
    /// `context` once, when the engine lets it go.
    ///
    /// # Safety
    /// `call` is safe to make with `context` from any thread the engine hands events on, through
    /// a shared borrow, for as long as the sink is held, and `drop` with `context` once, after
    /// the last call.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        // SAFETY: two function pointers of one size; `raw_decl_watch_call` alone calls it, as the
        // type it is erased from here.
        let call = unsafe { core::mem::transmute::<RawDeclWatchFn, CCall>(call) };
        Self::Plain(PlainCallback::<DeclWatchMarshal> {
            marshal: raw_decl_watch_call,
            call,
            context,
            drop: None,
            then: drop.map(|run| LetGo { run, at: context }),
        })
    }

    /// A C program's closure as its ABI holds it: `marshal(call, context, event)` for each event
    /// while `call` is given, `drop(context)` once when the engine lets it go, and `then` after
    /// that drop. The engine owns the closure's life: it lets it go once its last call has
    /// returned, and an undeclaration waits for that, as a matching listener's does.
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::c`]'s.
    pub unsafe fn c(
        marshal: DeclWatchMarshal,
        call: Option<CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<CDrop>,
        then: Option<LetGo>,
    ) -> Self {
        Self::Plain(PlainCallback::<DeclWatchMarshal>::new(
            marshal,
            no_decl_watch_call,
            call,
            context,
            drop,
            then,
        ))
    }

    /// A Rust program's closure, shared.
    pub fn shared(call: impl Fn(DeclWatchEvent<'_>) + Send + Sync + 'static) -> Self {
        Self::Shared(Arc::new(call))
    }

    /// Hand `event` to the callback.
    pub fn call(&self, event: DeclWatchEvent<'_>) {
        wz_session_core::callbacks::DeclWatchCallback::hand(self, event);
    }
}

impl wz_session_core::callbacks::DeclWatchCallback for DeclWatchSink {
    fn hand(&self, event: DeclWatchEvent<'_>) {
        match self {
            // SAFETY: the constructor's contract: the call may be made from here, now.
            Self::Plain(plain) => unsafe { (plain.marshal)(plain.call, plain.context, &event) },
            Self::Shared(call) => call(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// Counts a call in the first counter of the context, which the test's event names.
    unsafe fn count_call(context: *mut core::ffi::c_void, event: &DeclWatchEvent<'_>) {
        // SAFETY: the test hands two counters as the context.
        let counts = unsafe { &*context.cast::<[AtomicUsize; 2]>() };
        if event.declaration_id() == Some(5) {
            counts[0].fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Counts a drop in the second counter of the context.
    unsafe fn count_drop(context: *mut core::ffi::c_void) {
        // SAFETY: as `count_call`.
        let counts = unsafe { &*context.cast::<[AtomicUsize; 2]>() };
        counts[1].fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn a_raw_sink_calls_its_function_and_drops_its_context_once() {
        let counts = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let context = (&counts as *const [AtomicUsize; 2]).cast_mut().cast();
        // SAFETY: the counters outlive the sink, and both functions only count.
        let sink = unsafe { DeclWatchSink::raw(count_call, context, Some(count_drop)) };
        sink.call(DeclWatchEvent::Undeclared {
            id: 5,
            keyexpr: "",
            peer: None,
        });
        sink.call(DeclWatchEvent::Undeclared {
            id: 5,
            keyexpr: "",
            peer: None,
        });
        assert_eq!(counts[1].load(Ordering::SeqCst), 0, "held, not let go of");
        drop(sink);
        assert_eq!(counts[0].load(Ordering::SeqCst), 2, "each call reached it");
        assert_eq!(counts[1].load(Ordering::SeqCst), 1, "let go of once");
    }

    /// The ids each call of `marshal_into` saw, through the context the test hands.
    unsafe fn marshal_into(
        call: CCall,
        context: *mut core::ffi::c_void,
        event: &DeclWatchEvent<'_>,
    ) {
        // The id is handed as the argument's address, which the test's call reads as a number.
        let id = event.declaration_id().unwrap_or(0) as usize as *const core::ffi::c_void;
        // SAFETY: the test's call reads its argument as a number, never through it.
        unsafe { call(id, context) };
    }

    /// A C program's call: counts the id it is handed in the first counter of its context.
    unsafe extern "C" fn sum_ids(id: *const core::ffi::c_void, context: *mut core::ffi::c_void) {
        // SAFETY: as `count_call`.
        let counts = unsafe { &*context.cast::<[AtomicUsize; 2]>() };
        counts[0].fetch_add(id as usize, Ordering::SeqCst);
    }

    /// A C program's drop: counts in the second counter.
    unsafe extern "C" fn c_drop(context: *mut core::ffi::c_void) {
        // SAFETY: as `count_drop`.
        unsafe { count_drop(context) };
    }

    /// A C program's closure is called through the marshal it is held with, and let go of once,
    /// its drop and then what was held with it; one given no call is called never, its drop all
    /// the same. Turned red by a marshal skipped, a drop run twice or not at all, or a closure
    /// with no call that is called.
    #[test]
    fn a_c_sink_calls_through_its_marshal_and_lets_go_once() {
        let counts = [AtomicUsize::new(0), AtomicUsize::new(0)];
        let context = (&counts as *const [AtomicUsize; 2]).cast_mut().cast();
        let then = AtomicUsize::new(0);
        unsafe fn then_ran(at: *mut core::ffi::c_void) {
            // SAFETY: the test hands the counter.
            unsafe { &*at.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: the counters outlive the sinks, and every function only counts.
        let (sink, silent) = unsafe {
            (
                DeclWatchSink::c(
                    marshal_into,
                    Some(sum_ids),
                    context,
                    Some(c_drop),
                    Some(LetGo::new(
                        then_ran,
                        (&then as *const AtomicUsize).cast_mut().cast(),
                    )),
                ),
                DeclWatchSink::c(marshal_into, None, context, Some(c_drop), None),
            )
        };
        for id in [3, 4] {
            let event = DeclWatchEvent::Undeclared {
                id,
                keyexpr: "",
                peer: None,
            };
            sink.call(event);
            silent.call(event);
        }
        assert_eq!(counts[0].load(Ordering::SeqCst), 7, "each call, once each");
        assert_eq!(counts[1].load(Ordering::SeqCst), 0, "held, not let go of");
        drop(sink);
        assert_eq!(counts[1].load(Ordering::SeqCst), 1, "its drop, once");
        assert_eq!(then.load(Ordering::SeqCst), 1, "and what was held with it");
        drop(silent);
        assert_eq!(
            counts[1].load(Ordering::SeqCst),
            2,
            "a closure of no call drops"
        );
        assert_eq!(counts[0].load(Ordering::SeqCst), 7, "and was never called");
    }

    #[test]
    fn a_shared_sink_is_let_go_of_with_its_last_reference() {
        let token = Arc::new(());
        let held = Arc::clone(&token);
        let sink = DeclWatchSink::shared(move |_event: DeclWatchEvent<'_>| {
            let _ = &held;
        });
        sink.call(DeclWatchEvent::Synced { peer: None });
        assert_eq!(Arc::strong_count(&token), 2);
        drop(sink);
        assert_eq!(Arc::strong_count(&token), 1);
    }
}
