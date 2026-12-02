// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The query each thread's callback answers now. A callback that steps another session, or makes a
//! local get on its own, answers the inner query until it returns, so the answers a thread is
//! inside nest strictly: the innermost is entered last and left first. Each answer therefore lies
//! in the frame of the call that answers it ([`Heads::answering`]), linked to the thread's answer
//! before it, and the one static state is a head per thread, which a guard puts back as the call
//! returns or unwinds. Depth costs no static memory and has no bound of its own; only the threads
//! inside answers at once are bounded, by the table's rows. A static table rather than a
//! thread-local, because an MCU kernel gives a Rust image none.

#![deny(clippy::undocumented_unsafe_blocks)]

use wz_capi_port::os::{self, ThreadId};
use wz_capi_port::sync::Lock;
use wz_session_core::wire_id::RequestId;

/// A query a callback answers: its engine (by address), the generation of its link, and its
/// request id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) struct Answer {
    pub(in crate::engine) engine: usize,
    pub(in crate::engine) generation: u64,
    pub(in crate::engine) rid: RequestId,
}

/// One thread inside answers: the thread, and the address of its innermost [`Answer`], which lies
/// in the frame of the call answering it. `head` is never null while `thread` is set.
struct Row {
    thread: Option<ThreadId>,
    head: *const Answer,
}

impl Row {
    const FREE: Self = Self {
        thread: None,
        head: core::ptr::null(),
    };
}

// SAFETY: a row's head is read through only by the thread the row names (`Heads::innermost`),
// while the answer it points to lies in a live frame of that thread; any other thread reaches the
// row only under the lock, to read whether it names that thread, or to take it while it is free.
unsafe impl Send for Row {}

/// The heads of the threads inside answers at once, `N` of them.
pub(in crate::engine) struct Heads<const N: usize>(Lock<[Row; N]>);

/// The process's heads: one row for each thread that may be inside the program's callbacks at once.
pub(in crate::engine) static HEADS: Heads<{ wz_session_core::caps::CALLBACK_THREADS }> =
    Heads::new();

impl<const N: usize> Heads<N> {
    pub(in crate::engine) const fn new() -> Self {
        Self(Lock::new([Row::FREE; N]))
    }

    /// Run `body` with `answer` as the calling thread's innermost answer, and the answer before it
    /// innermost again once `body` returns or unwinds. A thread inside no answer yet, while every
    /// row is another thread's, runs `body` with no answer of its own: [`Self::innermost`] then
    /// answers `None` there, so no hold is taken on a query it cannot name.
    pub(in crate::engine) fn answering<R>(&self, answer: Answer, body: impl FnOnce() -> R) -> R {
        let thread = os::current();
        // `answer` stays in this frame, unmoved, until the guard below has put the head back: the
        // caller's `body` cannot reach it, and the guard is dropped before it.
        let address = core::ptr::from_ref(&answer);
        let entered = self.0.with(|rows| {
            let at = rows
                .iter()
                .position(|row| row.thread == Some(thread))
                .or_else(|| rows.iter().position(|row| row.thread.is_none()))?;
            let row = rows.get_mut(at)?;
            let outer = row.head;
            row.thread = Some(thread);
            row.head = address;
            Some(Entered {
                heads: self,
                at,
                outer,
            })
        });
        let out = body();
        drop(entered);
        out
    }

    /// The calling thread's innermost answer, `None` while it answers none.
    pub(in crate::engine) fn innermost(&self) -> Option<Answer> {
        let thread = os::current();
        let head = self.0.with(|rows| {
            rows.iter()
                .find(|row| row.thread == Some(thread))
                .map(|row| row.head)
        })?;
        // SAFETY: a row names a thread only while one of its calls to `answering` runs, and its
        // head is then the address of the answer in the frame of the innermost of those calls.
        // Answers nest strictly (LIFO): each call's guard puts the head back to the
        // answer before it as that call returns or unwinds, before its frame ends, and only the
        // owning thread writes its row's head. So the head read here, by the thread that owns the
        // row, names an answer whose frame is still live, and nothing writes it while it is read.
        Some(unsafe { *head })
    }
}

/// The calling thread inside one answer, from [`Heads::answering`] until it is dropped, which
/// puts back the answer before it.
struct Entered<'h, const N: usize> {
    heads: &'h Heads<N>,
    at: usize,
    /// The answer before this one, null where there is none.
    outer: *const Answer,
}

impl<const N: usize> Drop for Entered<'_, N> {
    fn drop(&mut self) {
        self.heads.0.with(|rows| {
            if let Some(row) = rows.get_mut(self.at) {
                row.head = self.outer;
                if self.outer.is_null() {
                    row.thread = None;
                }
            }
        });
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    fn answer(rid: RequestId) -> Answer {
        Answer {
            engine: 1,
            generation: 7,
            rid,
        }
    }

    /// Three answers nested on one thread: each is the innermost inside its own call, and the one
    /// before it is again once that call returns; none is left after the outermost. Turned red by
    /// a head not put back as a call returns (`Entered::drop`), or put back to no answer.
    #[test]
    fn nested_answers_are_innermost_in_turn_three_deep() {
        static HEADS: Heads<2> = Heads::new();
        assert_eq!(HEADS.innermost(), None, "CONTROL: no answer yet");
        HEADS.answering(answer(1), || {
            assert_eq!(HEADS.innermost(), Some(answer(1)));
            HEADS.answering(answer(2), || {
                assert_eq!(HEADS.innermost(), Some(answer(2)));
                HEADS.answering(answer(3), || {
                    assert_eq!(HEADS.innermost(), Some(answer(3)));
                });
                assert_eq!(HEADS.innermost(), Some(answer(2)));
            });
            assert_eq!(HEADS.innermost(), Some(answer(1)));
        });
        assert_eq!(HEADS.innermost(), None);
        assert!(
            HEADS
                .0
                .with(|rows| rows.iter().all(|row| row.thread.is_none())),
            "the thread's row is free once it answers nothing"
        );
    }

    /// A callback that panics inside the innermost answer leaves it: the answer before it is
    /// innermost again where the panic is caught, and none once the outermost returns. Turned red
    /// by a head put back by the call's return alone, which an unwind skips.
    #[test]
    fn a_panic_in_the_innermost_answer_puts_the_head_back() {
        static HEADS: Heads<2> = Heads::new();
        HEADS.answering(answer(1), || {
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                HEADS.answering(answer(2), || {
                    HEADS.answering(answer(3), || panic!("the program's callback panics"));
                });
            }));
            assert!(caught.is_err(), "CONTROL: the callback panicked");
            assert_eq!(HEADS.innermost(), Some(answer(1)));
        });
        assert_eq!(HEADS.innermost(), None);
    }

    /// Each thread reads its own innermost answer, and a thread past the rows, inside no answer
    /// yet, answers with none of its own rather than another's; once the row is let go of it
    /// enters. Turned red by a row found by anything but the calling thread, or a full table
    /// that takes a row another thread holds.
    #[test]
    fn a_thread_past_the_rows_answers_with_none_of_its_own() {
        use std::sync::mpsc;

        static HEADS: Heads<1> = Heads::new();
        let (inside, entered) = mpsc::channel();
        let (leave, left) = mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            HEADS.answering(answer(1), || {
                inside.send(HEADS.innermost()).expect("the test waits");
                left.recv().expect("the test lets go");
            });
        });
        assert_eq!(
            entered.recv().expect("the holder entered"),
            Some(answer(1)),
            "CONTROL: the holder took the one row"
        );
        HEADS.answering(answer(2), || assert_eq!(HEADS.innermost(), None));
        leave.send(()).expect("the holder waits");
        holder.join().expect("the holder returns");
        HEADS.answering(answer(2), || assert_eq!(HEADS.innermost(), Some(answer(2))));
    }
}
