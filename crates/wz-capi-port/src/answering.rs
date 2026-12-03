// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The query each thread's queryable callback answers, on an engine whose runtime hands a query to
//! its callback with a responder of the dispatch (the tokio registry's faces, a router node's
//! forwarder): the record of the call, which lies in the dispatch's frame for the call
//! ([`answering`]), and the calling thread's innermost one, which a reply and a keep by the
//! query's row read ([`reply`], [`keep`]), as the engine's
//! [`crate::SessionEngine::answer_query`] and [`crate::SessionEngine::keep_query`] do.
//!
//! The record lends the dispatch's responder for the length of the call, so a reply by the row is
//! written into it and leaves with the dispatch's replies, before its Final. Each call is handed a
//! row of its own, with the bit no kept query's row has ([`crate::CALL_ROWS`]) and the thread's
//! count of its calls, so a row held past its call names neither a later call's query nor a keep.
//! A host thread's own: the records are found through a thread-local head, which needs `std`.

use core::cell::Cell;
use core::ptr;

use wz_session_core::query_sink::{QueryView, ReplyOut};

use crate::{QueryRow, Refusal, CALL_ROWS};

/// How the engine of a call keeps its query past it, made from the query the call was handed: the
/// row the keep answers, or `None`, keeping nothing, where the engine finds no query to keep.
pub type Keep<'a> = &'a dyn Fn(&dyn QueryView) -> Result<Option<QueryRow>, Refusal>;

/// One call of a queryable's callback, in the frame of the dispatch that makes it.
struct Call<'a> {
    /// The engine the query arrived on, as it names itself to a reply by row.
    engine: usize,
    row: QueryRow,
    query: &'a dyn QueryView,
    /// The dispatch's responder, lent for the call: written only through [`reply`], by the
    /// thread the call runs on, one reply at a time.
    out: *mut (dyn ReplyOut + 'a),
    keep: Keep<'a>,
    /// Whether a reply is being written into `out` now, so a second is refused rather than
    /// handed the responder twice.
    writing: Cell<bool>,
    /// The record of the call this one runs inside of on the thread, null where there is none.
    outer: *const (),
}

std::thread_local! {
    /// The record of the innermost call the thread runs, null outside every call.
    static INNERMOST: Cell<*const ()> = const { Cell::new(ptr::null()) };
    /// How many calls the thread has made, which numbers each call's row.
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

/// Puts the record before a call back as the thread's innermost when the call returns or unwinds.
struct Entered(*const ());

impl Drop for Entered {
    fn drop(&mut self) {
        INNERMOST.with(|innermost| innermost.set(self.0));
    }
}

/// Lets the responder of a call go as a reply written into it returns or unwinds.
struct Writing<'a>(&'a Cell<bool>);

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Run `call` with the row of `query`, which the dispatch of `engine` hands a queryable's
/// callback with `out`, its responder, lent to every reply by that row on this thread until
/// `call` returns, and `keep`, how a keep by that row keeps the query.
pub fn answering<R>(
    engine: usize,
    query: &dyn QueryView,
    out: &mut dyn ReplyOut,
    keep: Keep<'_>,
    call: impl FnOnce(QueryRow) -> R,
) -> R {
    let count = CALLS.with(|calls| {
        let next = calls.get().wrapping_add(1) & !CALL_ROWS;
        calls.set(next);
        next
    });
    let row = QueryRow {
        generation: CALL_ROWS | count,
        rid: query.rid(),
    };
    let record = Call {
        engine,
        row,
        query,
        out: ptr::from_mut(out),
        keep,
        writing: Cell::new(false),
        outer: INNERMOST.with(Cell::get),
    };
    INNERMOST.with(|innermost| innermost.set(ptr::from_ref(&record).cast()));
    // Dropped before `record`, as it is declared after it: the head never names a record gone.
    let _entered = Entered(record.outer);
    call(row)
}

/// `read` of the calling thread's innermost call, when it is the call of the query `row` names
/// on `engine`; `None`, `read` not called, otherwise.
fn innermost<R>(engine: usize, row: QueryRow, read: impl FnOnce(&Call<'_>) -> R) -> Option<R> {
    let head = INNERMOST.with(Cell::get);
    if head.is_null() {
        return None;
    }
    // SAFETY: the head names a record only while the `answering` that put it there runs on this
    // thread, which puts back the one before it as it returns or unwinds, before the record's
    // frame ends (`Entered`); calls nest strictly, so the record named is in the frame of a call
    // this thread is inside of, for as long as `read`, which this thread runs now, borrows it.
    let call = unsafe { &*head.cast::<Call<'_>>() };
    (call.engine == engine && call.row == row).then(|| read(call))
}

/// `write` of the responder of the calling thread's innermost call, when it is the call of the
/// query `row` names on `engine`: `None`, `write` not called, otherwise, and while that
/// responder is already lent to a reply.
pub fn reply<R>(
    engine: usize,
    row: QueryRow,
    write: impl FnOnce(&mut dyn ReplyOut) -> R,
) -> Option<R> {
    innermost(engine, row, |call| {
        if call.writing.replace(true) {
            return None;
        }
        let _done = Writing(&call.writing);
        // SAFETY: the responder is the dispatch's, lent for the call, whose frame outlives this
        // borrow (`innermost`); the dispatch does not touch it while the call runs, and the flag
        // just taken keeps any other borrow of it out until this one ends.
        Some(write(unsafe { &mut *call.out }))
    })
    .flatten()
}

/// Keep the query of the calling thread's innermost call past it, when it is the call of the
/// query `row` names on `engine`: what the call's keep answers. `Ok(None)`, keeping nothing,
/// otherwise, a keep made anywhere else coming after the Final it was meant to hold.
pub fn keep(engine: usize, row: QueryRow) -> Result<Option<QueryRow>, Refusal> {
    innermost(engine, row, |call| (call.keep)(call.query)).unwrap_or(Ok(None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;
    use alloc::vec::Vec;
    use wz_session_core::sample::QosLevel;

    /// A query whose key is `demo/q`, of the request id it holds.
    struct Query(u32);

    impl QueryView for Query {
        fn keyexpr(&self) -> &str {
            "demo/q"
        }
        fn parameters(&self) -> Option<&[u8]> {
            None
        }
        fn attachment(&self) -> Option<&[u8]> {
            None
        }
        fn rid(&self) -> wz_session_core::wire_id::RequestId {
            self.0
        }
        fn qos(&self) -> QosLevel {
            QosLevel::DEFAULT
        }
    }

    /// A responder that notes each payload it is handed, named by the responder it is.
    struct Noted(&'static str, Vec<String>);

    impl ReplyOut for Noted {
        fn reply(&mut self, payload: &[u8]) {
            let text = String::from_utf8_lossy(payload);
            self.1.push(alloc::format!("{}:{text}", self.0));
        }
        fn reply_del(&mut self) {}
        fn reply_err(
            &mut self,
            _encoding_id: Option<u32>,
            _schema: Option<&[u8]>,
            _payload: &[u8],
        ) {
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// A keep that answers the row `7` of the query's request id.
    fn kept(query: &dyn QueryView) -> Result<Option<QueryRow>, Refusal> {
        Ok(Some(QueryRow {
            generation: 7,
            rid: query.rid(),
        }))
    }

    /// A reply by a call's row is written into the responder the dispatch lent it, in place, and
    /// a keep by it answers the engine's row; by another engine, another row, or outside every
    /// call, nothing is written and nothing kept. The CONTROL is the reply by the call's own row
    /// and engine. Turned red by an `innermost` that matches on the request id alone (the reply by
    /// a row of the same id and another call is then written) or a record read by copy.
    #[test]
    fn a_reply_by_a_calls_row_is_written_into_its_responder_and_no_other() {
        let mut out = Noted("out", Vec::new());
        let row = answering(1, &Query(5), &mut out, &kept, |row| {
            assert_eq!(reply(1, row, |out| out.reply(b"mine")), Some(()), "CONTROL");
            assert_eq!(reply(2, row, |out| out.reply(b"other engine")), None);
            let stale = QueryRow {
                generation: row.generation.wrapping_add(1),
                ..row
            };
            assert_eq!(reply(1, stale, |out| out.reply(b"other call")), None);
            assert_eq!(keep(1, row), kept(&Query(5)));
            assert_eq!(keep(2, row), Ok(None));
            row
        });
        assert_eq!(out.1, ["out:mine"]);
        assert_ne!(row.generation & CALL_ROWS, 0, "a call's row has the bit");
        assert_eq!(row.rid, 5);
        assert_eq!(
            reply(1, row, |out| out.reply(b"late")),
            None,
            "the call returned"
        );
        assert_eq!(keep(1, row), Ok(None));
        assert_eq!(out.1, ["out:mine"]);
    }

    /// Calls nest: a reply by the inner call's row is written into its responder, by the outer
    /// call's row into nothing while the inner call runs, and into the outer responder again once
    /// it returned; a panic in the inner call puts the outer back all the same. Turned red by an
    /// `answering` that does not put back the head before it (the outer's replies then find the
    /// inner record, or none) or puts it back only on a return.
    #[test]
    fn nested_calls_are_innermost_in_turn_and_a_panic_puts_the_outer_back() {
        let mut outer = Noted("outer", Vec::new());
        answering(1, &Query(1), &mut outer, &kept, |outer_row| {
            let mut inner = Noted("inner", Vec::new());
            answering(1, &Query(2), &mut inner, &kept, |inner_row| {
                assert_eq!(reply(1, inner_row, |out| out.reply(b"a")), Some(()));
                assert_eq!(reply(1, outer_row, |out| out.reply(b"b")), None);
            });
            assert_eq!(inner.1, ["inner:a"]);
            assert_eq!(reply(1, outer_row, |out| out.reply(b"c")), Some(()));
            let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut lost = Noted("lost", Vec::new());
                answering(1, &Query(3), &mut lost, &kept, |_| {
                    panic!("the callback panics")
                });
            }));
            assert!(unwound.is_err());
            assert_eq!(reply(1, outer_row, |out| out.reply(b"d")), Some(()));
        });
        assert_eq!(outer.1, ["outer:c", "outer:d"]);
        assert!(
            INNERMOST.with(Cell::get).is_null(),
            "no call left on the thread"
        );
    }

    /// A reply made while the responder is lent to another reply of the same call is refused
    /// rather than handed the responder twice, and the responder is lent again once the first
    /// returns. Turned red by a `reply` that does not take the flag (the second write is then a
    /// second mutable borrow of one responder).
    #[test]
    fn a_reply_inside_a_reply_is_refused() {
        let mut out = Noted("out", Vec::new());
        answering(1, &Query(4), &mut out, &kept, |row| {
            let inner = reply(1, row, |out| {
                out.reply(b"first");
                reply(1, row, |out| out.reply(b"second"))
            });
            assert_eq!(inner, Some(None), "the second reply is refused");
            assert_eq!(reply(1, row, |out| out.reply(b"third")), Some(()));
        });
        assert_eq!(out.1, ["out:first", "out:third"]);
    }
}
