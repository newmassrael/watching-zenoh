// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The query plane's vocabulary: a queryable's callback, which its row keeps and calls with the
//! holder of the face a query came in on, a query kept past its handler, and the reply callback of
//! one leg of a get.
//!
//! A queryable's handler answers through session-core's [`ReplyOut`] while it runs. A C program
//! may also KEEP the query (zenoh-pico's `z_query_take_from_loaned`, zenoh-c's `z_query_clone`)
//! and answer it later, from any thread: zenoh's `Query` carries the route it answers on, and the
//! query's `ResponseFinal` goes out when the last copy is dropped (`zenoh/src/api/queryable.rs` @
//! `impl Drop for QueryInner {`). How an engine holds the Final open and which route a reply
//! takes is the engine's; what an ABI needs of it is [`QueryHolder`] and [`HeldQueryId`].

use alloc::sync::Arc;
use core::mem::ManuallyDrop;

use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::reply_sink::ReplyView;
use wz_session_core::wire_id::RequestId;

use crate::Refusal;

/// The entity id a queryable is declared under on the wire, of the width [`crate::SubId`] has for
/// the same reason; what an ABI's object of the queryable keeps is its row ([`crate::EntityRow`]).
pub type QblId = wz_session_core::wire_id::EntityId;

/// A query a C program keeps past its handler, as the engine that keeps it names it
/// ([`QueryHolder::keep_query`]): plain values. Each keep is one hold of the query's
/// `ResponseFinal`, given back once ([`crate::SessionEngine::release_held`]): a query kept twice
/// is held twice, under one id or under two as the engine names its keeps.
#[must_use = "a kept query holds its Final until it is released (`SessionEngine::release_held`)"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldQueryId {
    /// What the engine knows the keep by beside its request id: the cooperative engine's
    /// generation of the link the query came in on, or the row and its turn in an engine's
    /// [`crate::HeldSlab`].
    pub generation: u64,
    /// The query's request id.
    pub rid: RequestId,
}

/// What a queryable's callbacks are minted with: the session a query arrives on, as far as a query
/// needs it.
pub trait QueryHolder: Send + Sync {
    /// Keep the query `view` describes past its handler, its `ResponseFinal` held until the id
    /// answered is released ([`crate::SessionEngine::release_held`]). The engine keeps of it only
    /// what a reply is built from beside its key (the replies its parameters accept and its QoS),
    /// so a keep holds none of the session's memory but its row: the caller keeps the key and the
    /// parameters itself, and hands the key to each reply ([`crate::SessionEngine::reply_held`]).
    /// Called from inside the handler, which is what makes the hold visible before the query's
    /// Final would otherwise go out. `Ok(None)` when `view` is not the query this thread's
    /// handler answers, which nothing can keep. Refused with [`Refusal::TableFull`] when the
    /// query's row holds as many holds as a count holds, and [`Refusal::Closed`] for a closed
    /// session.
    fn keep_query(&self, view: &dyn QueryView) -> Result<Option<HeldQueryId>, Refusal>;

    /// Whether the session has been closed: zenoh-pico refuses a reply on a query whose session
    /// is closed before it does anything else.
    fn session_closed(&self) -> bool;
}

/// A queryable's callback, as an ABI hands it to an engine: one for the declaration, kept in the
/// queryable's row and called through a shared borrow with the query, the responder its replies
/// are written into and what the face the query came in on holds queries through, which the call
/// borrows. Called from any thread and at any depth, as a subscriber's callback is
/// ([`crate::SubscriberSink`]), and let go of once, after its last call: its drop is the
/// program's.
pub enum QueryableSink {
    /// A C program's closure: its function, its context and its drop, held as they are, with no
    /// heap ([`Self::raw`]).
    Raw(RawQueryCallback),
    /// A C program's closure as its ABI holds it, with the word of the session its queries are
    /// kept on, handed to the ABI's marshal with each query ([`Self::c`]).
    C(ManuallyDrop<CQueryCallback>),
    /// A Rust program's closure, shared ([`Self::shared`]).
    Shared(ManuallyDrop<Arc<SharedQueryFn>>),
}

/// A Rust program's queryable callback, as [`QueryableSink::Shared`] shares it.
pub type SharedQueryFn = dyn Fn(&dyn QueryView, &mut dyn ReplyOut, &dyn QueryHolder) + Send + Sync;

/// The function a C program's queryable closure is called through ([`QueryableSink::Raw`]).
pub type RawQueryFn = unsafe fn(
    context: *mut core::ffi::c_void,
    query: &dyn QueryView,
    out: &mut dyn ReplyOut,
    holder: &dyn QueryHolder,
);

/// The parts of a C program's closure an engine calls ([`QueryableSink::Raw`]): plain values; the
/// drop runs once, when the [`QueryableSink`] holding them is dropped.
#[derive(Clone, Copy)]
pub struct RawQueryCallback {
    call: RawQueryFn,
    context: *mut core::ffi::c_void,
    drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
}

/// The word of the session a queryable's queries are kept on, as its ABI hands it to its row
/// ([`QueryableSink::c`]): two plain words the ABI made of its own reach of the session, read back
/// by the ABI's marshal for each query and let go of once, after the closure's drop, by `release`.
pub struct SessionWord {
    words: [usize; 2],
    release: Option<unsafe fn(words: [usize; 2])>,
}

impl SessionWord {
    /// `words`, let go of by `release` once, after the drop of the closure they are held with.
    ///
    /// # Safety
    /// `release`, when given, may be called with `words` once, on any thread.
    pub unsafe fn new(words: [usize; 2], release: Option<unsafe fn(words: [usize; 2])>) -> Self {
        Self { words, release }
    }

    /// The words, where the row keeps them: what the ABI's marshal reads its session from.
    pub fn words(&self) -> &[usize; 2] {
        &self.words
    }
}

impl Drop for SessionWord {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: `Self::new`'s contract: its one call, as the word is dropped once.
            unsafe { release(self.words) };
        }
    }
}

/// How a C program's queryable closure held by its ABI is called ([`QueryableSink::c`]): with its
/// function, its context and the session's word, the query, the responder its replies are written
/// into and what the face the query came in on holds queries through.
pub type CQueryMarshal = unsafe fn(
    call: crate::CCall,
    context: *mut core::ffi::c_void,
    session: &SessionWord,
    query: &dyn QueryView,
    out: &mut dyn ReplyOut,
    holder: &dyn QueryHolder,
);

/// The marshal of a C queryable closure given no function: it calls nothing.
fn no_query_call(
    _call: crate::CCall,
    _context: *mut core::ffi::c_void,
    _session: &SessionWord,
    _query: &dyn QueryView,
    _out: &mut dyn ReplyOut,
    _holder: &dyn QueryHolder,
) {
}

/// A C program's queryable closure as its ABI holds it in the row ([`QueryableSink::C`]): its
/// parts, let go of as a subscriber's are ([`crate::SubscriberSink::c`]), then the session's word.
pub struct CQueryCallback {
    plain: crate::PlainCallback<CQueryMarshal>,
    session: SessionWord,
}

// SAFETY: as `SubscriberSink`'s: a raw callback is made only by `QueryableSink::raw`, whose caller
// promises what the marker traits ask of it; the shared one is `Send + Sync` itself.
unsafe impl Send for QueryableSink {}
// SAFETY: as `Send`.
unsafe impl Sync for QueryableSink {}

impl QueryableSink {
    /// A C program's closure: `call` with `context` for each query, and `drop` with `context`
    /// once, when the engine lets it go.
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::raw`]'s.
    pub unsafe fn raw(
        call: RawQueryFn,
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        Self::Raw(RawQueryCallback {
            call,
            context,
            drop,
        })
    }

    /// A C program's closure as its ABI holds it, as a subscriber's ([`crate::SubscriberSink::c`]):
    /// `marshal(call, context, session, query, out, holder)` for each query while `call` is given,
    /// `drop(context)` once when the engine lets it go, `then` after that drop, and `session` let
    /// go of last.
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::c`]'s.
    pub unsafe fn c(
        marshal: CQueryMarshal,
        call: Option<crate::CCall>,
        context: *mut core::ffi::c_void,
        session: SessionWord,
        drop: Option<crate::CDrop>,
        then: Option<crate::LetGo>,
    ) -> Self {
        Self::C(ManuallyDrop::new(CQueryCallback {
            plain: crate::PlainCallback::new(marshal, no_query_call, call, context, drop, then),
            session,
        }))
    }

    /// A Rust program's closure, shared.
    pub fn shared(
        call: impl Fn(&dyn QueryView, &mut dyn ReplyOut, &dyn QueryHolder) + Send + Sync + 'static,
    ) -> Self {
        Self::Shared(ManuallyDrop::new(Arc::new(call)))
    }

    /// Hand `query` to the callback, its replies written into `out` and its holds taken through
    /// `holder`.
    pub fn call(&self, query: &dyn QueryView, out: &mut dyn ReplyOut, holder: &dyn QueryHolder) {
        match self {
            // SAFETY: `Self::raw`'s contract: the call may be made from here, now.
            Self::Raw(raw) => unsafe { (raw.call)(raw.context, query, out, holder) },
            // SAFETY: `Self::c`'s contract: the call may be made from here, now.
            Self::C(c) => unsafe {
                (c.plain.marshal)(
                    c.plain.call,
                    c.plain.context,
                    &c.session,
                    query,
                    out,
                    holder,
                )
            },
            Self::Shared(call) => call(query, out, holder),
        }
    }
}

impl Drop for QueryableSink {
    // Out of line, every form's parts let go of here and nowhere else: the sink is held in the
    // rows of several tables, and the drop of each wrote the forms' drops out in line.
    #[inline(never)]
    fn drop(&mut self) {
        match self {
            Self::Raw(RawQueryCallback {
                context,
                drop: Some(drop),
                ..
            }) => {
                // SAFETY: `Self::raw`'s contract: this is its one drop, after its last call,
                // since a call borrows the sink and the sink is dropped only once no borrow is left.
                unsafe { drop(*context) };
            }
            Self::Raw(_) => {}
            // SAFETY: the parts are held in no other place and dropped here alone, once, as the
            // sink is; nothing reads them after.
            Self::C(c) => unsafe { ManuallyDrop::drop(c) },
            // SAFETY: as the C form's.
            Self::Shared(call) => unsafe { ManuallyDrop::drop(call) },
        }
    }
}

/// The one callback of a get: it reads each reply any leg of the get delivers, and dropping it is
/// the get's end (its last leg's final, its timeout, the loss of its faces, its cancellation, with
/// its issue returned), whichever comes last ([`crate::SessionEngine::get`]). Called
/// through a shared borrow, from any thread and at any depth, as a subscriber's callback is
/// ([`crate::SubscriberSink`]).
pub enum ReplyCallback {
    /// A C program's closure: its function, its context and its drop, held as they are, with no
    /// heap ([`Self::raw`]).
    Raw(RawReplyCallback),
    /// A Rust program's closure, shared ([`Self::shared`]).
    Shared(ManuallyDrop<Arc<SharedReplyFn>>),
    /// A get of an owner the engine finds its gets by, with the tag its end hands back
    /// ([`Self::of_owner`]).
    Owned(OwnedReplyCallback),
}

/// A Rust program's reply callback, as [`ReplyCallback::Shared`] shares it.
pub type SharedReplyFn = dyn Fn(&dyn ReplyView) + Send + Sync;

/// The parts of a C program's closure an engine calls ([`ReplyCallback::Raw`]).
#[derive(Clone, Copy)]
pub struct RawReplyCallback {
    call: unsafe fn(context: *mut core::ffi::c_void, reply: &dyn ReplyView),
    context: *mut core::ffi::c_void,
    drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    told: Option<unsafe fn(context: *mut core::ffi::c_void, end: GetOutcome)>,
}

/// How a get ended, as an engine that keeps it tells the get's callback
/// ([`ReplyCallback::note_end`]) as it retires the get, before it lets the callback go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GetOutcome {
    /// Every leg of it is over, its Final come or the link it was asked on gone, or it reached
    /// nobody.
    Answered = 0,
    /// Its deadline passed before its legs were over.
    TimedOut = 1,
    /// Its fan's token, or its owner ([`crate::SessionEngine::cancel_gets_of`]), cancelled it.
    Cancelled = 2,
    /// Its session closed under it.
    Closed = 3,
}

/// The parts of an owner's get an engine calls ([`ReplyCallback::Owned`]): the owner, which a
/// cancellation of every get it asked finds the get by ([`crate::SessionEngine::cancel_gets_of`]),
/// and the caller's tag, which the get's row keeps and its end hands back.
#[derive(Clone, Copy)]
pub struct OwnedReplyCallback {
    call: unsafe fn(owner: *mut core::ffi::c_void, reply: &dyn ReplyView),
    owner: *mut core::ffi::c_void,
    tag: u64,
    end: unsafe fn(owner: *mut core::ffi::c_void, tag: u64),
}

// SAFETY: as `SubscriberSink`'s: a raw callback is made only by `ReplyCallback::raw`, and an
// owner's only by `ReplyCallback::of_owner`, whose callers promise what the marker traits ask of
// it.
unsafe impl Send for ReplyCallback {}
// SAFETY: as `Send`.
unsafe impl Sync for ReplyCallback {}

impl ReplyCallback {
    /// A C program's closure: `call` with `context` for each reply, and `drop` with `context`
    /// once, at the get's end.
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::raw`]'s.
    pub unsafe fn raw(
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &dyn ReplyView),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        Self::Raw(RawReplyCallback {
            call,
            context,
            drop,
            told: None,
        })
    }

    /// [`Self::raw`], told how its get ended: `told` with `context` and the end, by an engine
    /// that keeps how each get ended ([`crate::SessionEngine::tells_get_ends`]), before `drop`.
    ///
    /// # Safety
    /// As [`Self::raw`]'s; `told` may be called from any thread with the engine's locks held, so
    /// it reaches nothing of the session.
    pub unsafe fn raw_told(
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &dyn ReplyView),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
        told: unsafe fn(context: *mut core::ffi::c_void, end: GetOutcome),
    ) -> Self {
        Self::Raw(RawReplyCallback {
            call,
            context,
            drop,
            told: Some(told),
        })
    }

    /// A Rust program's closure, shared.
    pub fn shared(call: impl Fn(&dyn ReplyView) + Send + Sync + 'static) -> Self {
        Self::Shared(ManuallyDrop::new(Arc::new(call)))
    }

    /// A get of `owner`: `call` with `owner` for each reply, and `end` with `owner` and `tag`
    /// once, at the get's end, which hands back the tag its row kept. Every get of `owner` is ended
    /// at once by [`crate::SessionEngine::cancel_gets_of`].
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::raw`]'s, `owner` as its context.
    pub unsafe fn of_owner(
        call: unsafe fn(owner: *mut core::ffi::c_void, reply: &dyn ReplyView),
        owner: *mut core::ffi::c_void,
        tag: u64,
        end: unsafe fn(owner: *mut core::ffi::c_void, tag: u64),
    ) -> Self {
        Self::Owned(OwnedReplyCallback {
            call,
            owner,
            tag,
            end,
        })
    }

    /// The owner the get was asked for, which [`crate::SessionEngine::cancel_gets_of`] finds it
    /// by; `None` for a get of no owner.
    pub fn owner(&self) -> Option<*const core::ffi::c_void> {
        match self {
            Self::Owned(owned) => Some(owned.owner.cast_const()),
            _ => None,
        }
    }

    /// Tell the callback how its get ended ([`Self::raw_told`]); nothing for one told no end.
    /// The engine calls it as it retires the get, once, before the callback is let go of.
    pub fn note_end(&self, end: GetOutcome) {
        if let Self::Raw(RawReplyCallback {
            context,
            told: Some(told),
            ..
        }) = *self
        {
            // SAFETY: `Self::raw_told`'s contract: `told` may be called from here, now.
            unsafe { told(context, end) };
        }
    }

    /// Hand `reply` to the callback.
    pub fn call(&self, reply: &dyn ReplyView) {
        match self {
            // SAFETY: `Self::raw`'s contract: the call may be made from here, now.
            Self::Raw(raw) => unsafe { (raw.call)(raw.context, reply) },
            Self::Shared(call) => call(reply),
            // SAFETY: `Self::of_owner`'s contract, as the raw form's.
            Self::Owned(owned) => unsafe { (owned.call)(owned.owner, reply) },
        }
    }
}

impl Drop for ReplyCallback {
    // Out of line, every form's parts let go of here and nowhere else: each get's end carried
    // the match and the shared form's count.
    #[inline(never)]
    fn drop(&mut self) {
        match self {
            Self::Raw(RawReplyCallback {
                context,
                drop: Some(drop),
                ..
            }) => {
                // SAFETY: `Self::raw`'s contract: this is its one drop, at the get's end.
                unsafe { drop(*context) };
            }
            Self::Raw(_) => {}
            Self::Owned(OwnedReplyCallback {
                owner, tag, end, ..
            }) => {
                // SAFETY: `Self::of_owner`'s contract: this is its one end, with the tag it kept.
                unsafe { end(*owner, *tag) };
            }
            // SAFETY: the count is held in no other place and let go of here alone, once, as the
            // callback is; nothing reads it after.
            Self::Shared(call) => unsafe { ManuallyDrop::drop(call) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::sample::QosLevel;

    struct Query;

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
            7
        }
        fn qos(&self) -> QosLevel {
            QosLevel::DEFAULT
        }
    }

    struct Out;

    impl ReplyOut for Out {
        fn send(
            &mut self,
            _parts: wz_session_core::query_sink::AnswerParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            Ok(())
        }
        fn send_err(
            &mut self,
            _parts: wz_session_core::query_sink::ErrParts<'_>,
        ) -> Result<(), wz_session_core::query_sink::ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _zid: &[u8], _eid: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    /// A face's holder whose session is closed or not.
    struct Holder(bool);

    impl QueryHolder for Holder {
        fn keep_query(&self, _view: &dyn QueryView) -> Result<Option<HeldQueryId>, Refusal> {
            Ok(None)
        }

        fn session_closed(&self) -> bool {
            self.0
        }
    }

    #[derive(Default)]
    struct Counts {
        calls: AtomicUsize,
        closed_seen: AtomicUsize,
        drops: AtomicUsize,
        released: AtomicUsize,
    }

    unsafe fn count_call(
        context: *mut c_void,
        query: &dyn QueryView,
        _out: &mut dyn ReplyOut,
        holder: &dyn QueryHolder,
    ) {
        let counts = &*(context as *const Counts);
        assert_eq!(query.keyexpr(), "demo/q");
        counts.calls.fetch_add(1, Ordering::SeqCst);
        if holder.session_closed() {
            counts.closed_seen.fetch_add(1, Ordering::SeqCst);
        }
    }

    unsafe fn count_drop(context: *mut c_void) {
        (*(context as *const Counts))
            .drops
            .fetch_add(1, Ordering::SeqCst);
    }

    /// A C program's queryable closure kept as one sink is called with the holder of each face a
    /// query came in on, through a shared borrow, and its drop runs once, when the sink is let go.
    #[test]
    fn a_raw_row_sink_is_called_with_each_faces_holder_and_dropped_once() {
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives the sink, and its counters may be touched from anywhere.
        let sink = unsafe { QueryableSink::raw(count_call, context, Some(count_drop)) };
        sink.call(&Query, &mut Out, &Holder(true));
        sink.call(&Query, &mut Out, &Holder(false));
        sink.call(&Query, &mut Out, &Holder(true));
        assert_eq!(counts.calls.load(Ordering::SeqCst), 3);
        assert_eq!(counts.closed_seen.load(Ordering::SeqCst), 2);
        assert_eq!(counts.drops.load(Ordering::SeqCst), 0, "held, not dropped");
        drop(sink);
        assert_eq!(counts.drops.load(Ordering::SeqCst), 1);
    }

    unsafe extern "C" fn c_call(_argument: *const c_void, _context: *mut c_void) {}

    unsafe extern "C" fn c_drop(context: *mut c_void) {
        count_drop(context);
    }

    unsafe fn marshal_counting(
        _call: crate::CCall,
        context: *mut c_void,
        session: &SessionWord,
        query: &dyn QueryView,
        out: &mut dyn ReplyOut,
        holder: &dyn QueryHolder,
    ) {
        assert_eq!(session.words()[1], 42, "the word the closure was held with");
        count_call(context, query, out, holder);
    }

    unsafe fn release_words(words: [usize; 2]) {
        let counts = &*(words[0] as *const Counts);
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            1,
            "the session's word goes after the closure's drop"
        );
        counts.released.fetch_add(1, Ordering::SeqCst);
    }

    /// A C program's queryable closure held by its ABI hands its marshal the session's word with
    /// each query and the holder of the face it came in on; let go of, its drop runs once and the
    /// word is let go of once after it. Turned red by a marshal handed another word, a word let go
    /// of before the drop or never, or a drop run twice.
    #[test]
    fn a_c_row_sink_hands_its_marshal_the_session_word_and_lets_it_go_after_the_closure() {
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives the sink, and its counters may be touched from anywhere; the
        // word's release reads it once.
        let sink = unsafe {
            let session = SessionWord::new([context as usize, 42], Some(release_words));
            QueryableSink::c(
                marshal_counting,
                Some(c_call),
                context,
                session,
                Some(c_drop),
                None,
            )
        };
        sink.call(&Query, &mut Out, &Holder(false));
        sink.call(&Query, &mut Out, &Holder(true));
        assert_eq!(counts.calls.load(Ordering::SeqCst), 2);
        assert_eq!(counts.closed_seen.load(Ordering::SeqCst), 1);
        assert_eq!(
            (
                counts.drops.load(Ordering::SeqCst),
                counts.released.load(Ordering::SeqCst)
            ),
            (0, 0),
            "held, not let go of"
        );
        drop(sink);
        assert_eq!(
            (
                counts.drops.load(Ordering::SeqCst),
                counts.released.load(Ordering::SeqCst)
            ),
            (1, 1)
        );
    }

    unsafe fn ignore_reply(_context: *mut c_void, _reply: &dyn ReplyView) {}

    unsafe fn note_told(context: *mut c_void, end: GetOutcome) {
        let counts = &*(context as *const Counts);
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            0,
            "an end is told before the drop"
        );
        counts.calls.store(end as usize + 1, Ordering::SeqCst);
    }

    /// A callback made told is handed the end its engine notes, before its drop; one made plain,
    /// and a Rust program's, are told nothing. Turned red by `note_end` not calling `told`, or by
    /// `raw` making a callback that is told.
    #[test]
    fn a_reply_callback_made_told_is_handed_the_end_its_engine_notes() {
        let told = Counts::default();
        let context = &told as *const Counts as *mut c_void;
        // SAFETY: `told` outlives the callback, and its counters may be touched from anywhere.
        let callback =
            unsafe { ReplyCallback::raw_told(ignore_reply, context, Some(count_drop), note_told) };
        callback.note_end(GetOutcome::TimedOut);
        assert_eq!(
            told.calls.load(Ordering::SeqCst),
            GetOutcome::TimedOut as usize + 1
        );
        drop(callback);
        assert_eq!(told.drops.load(Ordering::SeqCst), 1);

        let plain = Counts::default();
        let context = &plain as *const Counts as *mut c_void;
        // SAFETY: as above.
        let callback = unsafe { ReplyCallback::raw(ignore_reply, context, Some(count_drop)) };
        callback.note_end(GetOutcome::Cancelled);
        drop(callback);
        assert_eq!(
            plain.calls.load(Ordering::SeqCst),
            0,
            "a plain callback is told nothing"
        );
        assert_eq!(plain.drops.load(Ordering::SeqCst), 1);
        ReplyCallback::shared(|_| {}).note_end(GetOutcome::Closed);
    }

    /// A Rust program's closure is called with the query, the responder and the holder it is
    /// handed.
    #[test]
    fn a_shared_row_sink_reads_the_holder_it_is_handed() {
        let closed_seen = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&closed_seen);
        let sink = QueryableSink::shared(move |query, _out, holder| {
            assert_eq!(query.rid(), 7);
            if holder.session_closed() {
                seen.fetch_add(1, Ordering::SeqCst);
            }
        });
        sink.call(&Query, &mut Out, &Holder(false));
        sink.call(&Query, &mut Out, &Holder(true));
        assert_eq!(closed_seen.load(Ordering::SeqCst), 1);
    }

    /// The shared forms of a queryable's and a get's callbacks let their closure go with the
    /// sink, once, and not while it is held; a get's raw form runs its drop once and an owner's
    /// get its end once, with the tag it kept. Turned red by a drop that keeps a shared form's
    /// count (the closure never let go of), lets it go while the sink is held, or runs a raw
    /// drop or an owner's end twice or not at all.
    #[test]
    fn every_form_of_a_callback_lets_its_parts_go_once_with_the_sink() {
        let held = Arc::new(());
        let kept = Arc::clone(&held);
        let queryable = QueryableSink::shared(move |_query, _out, _holder| {
            let _ = &kept;
        });
        let kept = Arc::clone(&held);
        let shared = ReplyCallback::shared(move |_reply| {
            let _ = &kept;
        });
        assert_eq!(Arc::strong_count(&held), 3, "each closure holds its copy");
        drop(queryable);
        assert_eq!(
            Arc::strong_count(&held),
            2,
            "the queryable's closure let go"
        );
        drop(shared);
        assert_eq!(Arc::strong_count(&held), 1, "the get's closure let go");

        unsafe fn no_reply(_context: *mut c_void, _reply: &dyn ReplyView) {}
        unsafe fn ended(owner: *mut c_void, tag: u64) {
            (*(owner as *const Counts))
                .drops
                .fetch_add(usize::try_from(tag).unwrap_or(0), Ordering::SeqCst);
        }
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives both callbacks, and its counters may be touched from anywhere.
        let raw = unsafe { ReplyCallback::raw(no_reply, context, Some(count_drop)) };
        // SAFETY: as above.
        let owned = unsafe { ReplyCallback::of_owner(no_reply, context, 10, ended) };
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            0,
            "held, not let go of"
        );
        drop(raw);
        assert_eq!(counts.drops.load(Ordering::SeqCst), 1, "the raw drop, once");
        drop(owned);
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            11,
            "the owner's end, with its tag"
        );
    }
}
