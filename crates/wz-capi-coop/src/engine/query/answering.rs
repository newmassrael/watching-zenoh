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
//!
//! The record is what a reply the callback makes is built from (the replies the query accepts,
//! its QoS, its key's facts), so the query's row keeps none of it, and the turn's one hold on the
//! link's replies, which the record's `raised` flag says is taken: a reply reads the record by
//! reference ([`Heads::with_innermost`]) and writes the flag through it.

#![deny(clippy::undocumented_unsafe_blocks)]

use core::cell::Cell;

use wz_platform::os::{self, ThreadId};
use wz_platform::sync::Lock;
use wz_session_core::keyexpr_match::KeyFacts;
use wz_session_core::reply_acceptance::ReplyKeyExpr;
use wz_session_core::sample::QosLevel;
use wz_session_core::wire_id::RequestId;

/// A query a callback answers: its engine (by address), the generation of its link and its request
/// id, which name it, and what each reply the callback makes is built from.
pub(in crate::engine) struct Answer {
    pub(in crate::engine) engine: usize,
    pub(in crate::engine) generation: u64,
    pub(in crate::engine) rid: RequestId,
    /// The replies the query's parameters accept.
    pub(in crate::engine) accept: ReplyKeyExpr,
    /// The query's QoS, which its replies take.
    pub(in crate::engine) qos: QosLevel,
    /// The facts of the query's key, found once for the call.
    pub(in crate::engine) facts: KeyFacts,
    /// Where the query's replies go: the place of the engine its row came by, read off the row
    /// once for the answer (`FinalHolds::place_of`), which they go to while that place holds the
    /// session of `generation`. `None` for a query that holds no row, whose replies go nowhere.
    pub(in crate::engine) at: Option<usize>,
    /// Whether a reply of this turn raised the hold on the link's replies, which the turn's end
    /// lets go of.
    pub(in crate::engine) raised: Cell<bool>,
}

impl Answer {
    /// Whether this is the answer to the query `generation` and `rid` name on the engine at
    /// `engine`.
    pub(in crate::engine) fn names(&self, engine: usize, generation: u64, rid: RequestId) -> bool {
        self.engine == engine && self.generation == generation && self.rid == rid
    }
}

/// One thread inside answers: the thread, and the address of its innermost [`Answer`], which lies
/// in the frame of the caller of the call answering it. `head` is never null while `thread` is
/// set.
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
    /// row is another thread's, runs `body` with no answer of its own: [`Self::with_innermost`]
    /// then answers `None` there, so no hold is taken and no reply is built on a query it cannot
    /// name.
    pub(in crate::engine) fn answering<R>(&self, answer: &Answer, body: impl FnOnce() -> R) -> R {
        let thread = os::current();
        // `answer` is borrowed for the whole call, so it lies where it is, unmoved, until the guard
        // below has put the head back, which happens before this call returns.
        let address = core::ptr::from_ref(answer);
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

    /// `read` of the calling thread's innermost answer, read where it lies; `None`, `read` not
    /// called, while the thread answers none.
    pub(in crate::engine) fn with_innermost<R>(
        &self,
        read: impl FnOnce(&Answer) -> R,
    ) -> Option<R> {
        let thread = os::current();
        let head = self.0.with(|rows| {
            rows.iter()
                .find(|row| row.thread == Some(thread))
                .map(|row| row.head)
        })?;
        // SAFETY: a row names a thread only while one of its calls to `answering` runs, and its
        // head is then the address of the answer that call borrows, which outlives it. Answers
        // nest strictly (LIFO): each call's guard puts the head back to the answer before it as
        // that call returns or unwinds, before its borrow ends, and only the owning thread writes
        // its row's head. So the head read here, by the thread that owns the row, names an answer
        // still borrowed by a call this thread is inside of, for as long as `read` runs, which this
        // thread runs before it returns from that call. The answer is only ever borrowed shared,
        // and its one written field is a `Cell`, written by this thread alone.
        Some(read(unsafe { &*head }))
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
            accept: ReplyKeyExpr::default(),
            qos: QosLevel::DEFAULT,
            facts: KeyFacts::default(),
            at: None,
            raised: Cell::new(false),
        }
    }

    /// The request id of the calling thread's innermost answer, `None` while it answers none.
    fn innermost<const N: usize>(heads: &Heads<N>) -> Option<RequestId> {
        heads.with_innermost(|answer| answer.rid)
    }

    /// Three answers nested on one thread: each is the innermost inside its own call, and the one
    /// before it is again once that call returns; none is left after the outermost. Turned red by
    /// a head not put back as a call returns (`Entered::drop`), or put back to no answer.
    #[test]
    fn nested_answers_are_innermost_in_turn_three_deep() {
        static HEADS: Heads<2> = Heads::new();
        assert_eq!(innermost(&HEADS), None, "CONTROL: no answer yet");
        HEADS.answering(&answer(1), || {
            assert_eq!(innermost(&HEADS), Some(1));
            HEADS.answering(&answer(2), || {
                assert_eq!(innermost(&HEADS), Some(2));
                HEADS.answering(&answer(3), || {
                    assert_eq!(innermost(&HEADS), Some(3));
                });
                assert_eq!(innermost(&HEADS), Some(2));
            });
            assert_eq!(innermost(&HEADS), Some(1));
        });
        assert_eq!(innermost(&HEADS), None);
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
        HEADS.answering(&answer(1), || {
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                HEADS.answering(&answer(2), || {
                    HEADS.answering(&answer(3), || panic!("the program's callback panics"));
                });
            }));
            assert!(caught.is_err(), "CONTROL: the callback panicked");
            assert_eq!(innermost(&HEADS), Some(1));
        });
        assert_eq!(innermost(&HEADS), None);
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
            HEADS.answering(&answer(1), || {
                inside.send(innermost(&HEADS)).expect("the test waits");
                left.recv().expect("the test lets go");
            });
        });
        assert_eq!(
            entered.recv().expect("the holder entered"),
            Some(1),
            "CONTROL: the holder took the one row"
        );
        HEADS.answering(&answer(2), || assert_eq!(innermost(&HEADS), None));
        leave.send(()).expect("the holder waits");
        holder.join().expect("the holder returns");
        HEADS.answering(&answer(2), || assert_eq!(innermost(&HEADS), Some(2)));
    }
    /// The innermost record is read where its caller holds it, not as a copy: a flag a reply
    /// writes through it is the caller's after the call, and the record read is the caller's own,
    /// by address. Turned red by a `with_innermost` that hands `read` a copy of the record (the
    /// turn's hold on the link's replies then raised again by each reply and never let go of).
    #[test]
    fn the_innermost_record_is_read_in_place_and_written_through() {
        static HEADS: Heads<1> = Heads::new();
        let record = answer(4);
        HEADS.answering(&record, || {
            assert_eq!(
                HEADS.with_innermost(|read| core::ptr::eq(read, &record)),
                Some(true),
                "the caller's record, where it lies"
            );
            HEADS.with_innermost(|read| read.raised.set(true));
        });
        assert!(record.raised.get(), "written through the record");
        assert!(record.names(1, 7, 4), "CONTROL: the record names its query");
        assert!(!record.names(1, 8, 4), "another link's query is another");
    }
}
