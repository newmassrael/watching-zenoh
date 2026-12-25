// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tracing span of the code that opens or closes a session, carried onto the threads and the
//! tasks an engine does that work on, when `tracing-instrument` is on.
//!
//! Upstream's `open` starts its runtime from the caller's context (`zenoh/src/api/session.rs` @
//! `runtime.start().await?;`), and the runtime spawns its listeners, dials and scouting through its
//! task controller (`zenoh/src/net/runtime/mod.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, future)`, called as
//! `zenoh/src/net/runtime/orchestrator.rs` @ `self.spawn_abortable(async move {`), which wraps each
//! future in the span current at the spawn (`commons/zenoh-task/src/lib.rs` @
//! `let future = tracing::Instrument::instrument(future, tracing::Span::current());`). A scout is
//! a task of the same controller's kind (`zenoh/src/api/scouting.rs` @
//! `let task = TerminatableTask::spawn(`). Its close runs on the runtime's pool through
//! `zenoh/src/api/builders/close.rs` @ `ZRuntime::Net.block_in_place(self.into_future())`, which
//! carries the caller's span onto the future (`commons/zenoh-runtime/src/lib.rs` @
//! `let f = tracing::Instrument::instrument(f, tracing::Span::current());`), and closes the task
//! controller and the transports inside it (`zenoh/src/api/session.rs` @
//! `self.0.task_controller.terminate_all_async().await;`). So everything a session does on the
//! network, from its open to its close, happens in the span of the code that asked for it.
//!
//! An engine runs that work on threads of its own (the cooperative engine's read task, its
//! keep-alive thread, its autoconnect and the sends it moves off the read; the tokio engine's drive
//! and faces) or on local tasks of such a thread, and the facade crate runs a close where blocking
//! is allowed. A span is current per thread, so no such crossing carries it by itself: the span is
//! taken where the crossing starts ([`CallerSpan::current`]) and entered again on the far side,
//! around the thread's work ([`CallerSpan::in_scope`]) or around a task's every poll
//! ([`CallerSpan::carry`]). What runs inside then crosses on with the span it runs in, so a thread
//! started by a thread that carries the span carries it too.
//!
//! It lives below every engine so that one carrier serves whichever engine a build selects, and
//! the facade's close takes the same one.
//!
//! One public shape in every build, the feature deciding only what is inside, as upstream writes
//! its own (`#[cfg]` on the statement that wraps the future): without the feature the type holds
//! nothing and each method is the identity, so a build that does not ask, an image without `std`
//! among them, pays nothing.

use core::future::Future;

/// The span current where a session's work crosses onto another thread or task.
#[derive(Clone, Debug)]
pub struct CallerSpan {
    /// A word, whatever a span holds: it crosses in the body of a thread, whose room is the
    /// record's (`wz_host_sync::BODY_BYTES`). Nothing where no span is current.
    #[cfg(feature = "tracing-instrument")]
    span: Option<std::boxed::Box<tracing::Span>>,
}

impl CallerSpan {
    /// The span current on this thread.
    pub fn current() -> Self {
        Self {
            #[cfg(feature = "tracing-instrument")]
            span: Some(tracing::Span::current())
                .filter(|span| !span.is_none())
                .map(std::boxed::Box::new),
        }
    }

    /// `future`, polled inside this span wherever it is polled.
    pub fn carry<F: Future>(self, future: F) -> impl Future<Output = F::Output> {
        #[cfg(feature = "tracing-instrument")]
        {
            let span = self.span.map_or_else(tracing::Span::none, |span| *span);
            tracing::Instrument::instrument(future, span)
        }
        #[cfg(not(feature = "tracing-instrument"))]
        {
            future
        }
    }

    /// `f`, run inside this span on the calling thread.
    pub fn in_scope<R>(&self, f: impl FnOnce() -> R) -> R {
        #[cfg(feature = "tracing-instrument")]
        let _inside = self.span.as_ref().map(|span| span.enter());
        f()
    }
}

#[cfg(all(test, feature = "tracing-instrument"))]
mod tests {
    extern crate std;

    use std::task::{Context, Poll, Waker};

    use super::*;

    /// `future` polled once, on the calling thread, with a waker that wakes nothing: the futures
    /// polled here are ready on their first poll.
    fn poll_once<F: Future>(future: F) -> Poll<F::Output> {
        let mut future = core::pin::pin!(future);
        future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
    }

    /// The two crossings carry the span taken before them: a task polled after the span was left
    /// and a closure run on another thread both find it current. With the feature off the type
    /// carries nothing, which the facade's tests of an open and a close hold as their control.
    #[test]
    fn a_task_and_a_thread_run_in_the_span_taken_before_they_cross() {
        // A run of the checker's holds one thread at a time, so the two are never beside each other.
        wz_host_sync::model::check(|| {
            let dispatch = tracing::Dispatch::new(tracing_subscriber::registry());
            tracing::dispatcher::with_default(&dispatch, || {
                let caller = tracing::info_span!("caller");
                assert!(caller.id().is_some(), "the subscriber gives spans ids");
                let taken = caller.in_scope(CallerSpan::current);
                assert_eq!(
                    tracing::Span::current().id(),
                    None,
                    "the span was left before the crossings"
                );
                let polled =
                    poll_once(taken.clone().carry(async { tracing::Span::current().id() }));
                assert_eq!(
                    polled,
                    Poll::Ready(caller.id()),
                    "the task is polled in the span"
                );
                let on_thread = wz_host_sync::model::scope(|scope| {
                    scope
                        .spawn(|| {
                            tracing::dispatcher::with_default(&dispatch, || {
                                taken.in_scope(|| tracing::Span::current().id())
                            })
                        })
                        .join()
                });
                assert_eq!(on_thread, caller.id(), "the thread runs in the span");
            });
        });
    }
}
