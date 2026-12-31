// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The query plane's vocabulary: a queryable's callback, which its row keeps and calls with the
//! query and the plain name of its row ([`QueryRow`]), a query kept past its callback, and the
//! reply callback of one leg of a get.
//!
//! A queryable's callback answers by the row it is handed
//! ([`crate::SessionApi::reply_query`]); no responder and no holder is lent to it. A program
//! may also KEEP the query (zenoh-pico's `z_query_take_from_loaned`, zenoh-c's `z_query_clone`)
//! and answer it later, from any thread ([`crate::SessionApi::keep_query`]): zenoh's `Query`
//! carries the route it answers on, and the query's `ResponseFinal` goes out when the last copy
//! is dropped (`zenoh/src/api/queryable.rs` @ `impl Drop for QueryInner {`). How an engine holds
//! the Final open and which route a reply takes is the engine's.

use alloc::sync::Arc;
use core::mem::ManuallyDrop;

use wz_session_core::query_sink::{
    ByValue, QueryAnswer, QueryRef, ReplyError, ReplyFrom, ReplyOut,
};
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::session_zid::SessionZid;

pub use wz_session_core::session_tables::ShortOf;

use crate::SessionApi;

/// The entity id a queryable is declared under on the wire, of the width [`crate::SubId`] has for
/// the same reason; what an ABI's object of the queryable keeps is its row ([`crate::EntityRow`]).
pub type QblId = wz_session_core::wire_id::EntityId;

/// A query an engine answers, named as its engine names the query's row: a reply names it
/// ([`crate::SessionApi::reply_query`]), and so does a program that keeps the query past the
/// callback ([`crate::SessionApi::keep_query`]), by the row the keep answers. The session's
/// tables name it, so a callback set types its queryable's callback by it.
pub use wz_session_core::query_sink::{QueryRow, CALL_ROWS};

/// Answer the query `row` names on `engine` with what `write` writes into a responder of it: each
/// answer, with the responder and the timestamp stack set on the responder when it is written,
/// answered by value ([`SessionApi::reply_query`]), which refuses it to `write`. The way a
/// handler that writes several replies, or names its responder on the responder, answers a query
/// its engine answers by row. Refused with [`ReplyError::NoQuery`] when an answer was refused
/// because no query answers by `row`: `write` is called all the same, and each of its answers
/// is refused.
pub fn answer_query<E: SessionApi + ?Sized>(
    engine: &E,
    row: QueryRow,
    query_key: &str,
    write: &mut dyn FnMut(&mut dyn ReplyOut),
) -> Result<(), ReplyError> {
    let mut out = ByValue::new(|answer: &QueryAnswer<'_>, from: ReplyFrom<'_>| {
        engine.reply_query(row, query_key, answer, from)
    });
    write(&mut out);
    out.answered()
}

/// Answer the query `row` names on `engine` as the queryable declared under `queryable`
/// ([`answer_query`]): each answer `write` writes, a sample, a delete and an error
/// alike, names the session's zid and that id in its Response's responder extension, as zenoh's
/// queryable names itself (`zenoh/src/api/queryable.rs` @ `eid: self.eid,`, for an error
/// `zenoh/src/api/builders/reply.rs` @ `eid: self.query.eid,`). A querier reads it back as the
/// reply's replier.
pub fn answer_as<E: SessionApi + ?Sized>(
    engine: &E,
    row: QueryRow,
    query_key: &str,
    queryable: QblId,
    write: &mut dyn FnMut(&mut dyn ReplyOut),
) -> Result<(), ReplyError> {
    let zid = engine.session_zid();
    answer_query(engine, row, query_key, &mut |out| {
        out.with_responder(zid.as_slice(), queryable);
        write(out);
    })
}

/// A queryable's callback, as an ABI hands it to an engine: one for the declaration, kept in the
/// queryable's row and called through a shared borrow with the query and its row, by which the
/// callback answers it and keeps it ([`QueryRow`]), and the id the queryable was declared under,
/// which a Rust program's replies name; a C program's closure is called as its ABI calls it, with
/// no id. Called from any thread and at any depth, as
/// a subscriber's callback is ([`crate::SubscriberSink`]), and let go of once, after its last
/// call: its drop is the program's.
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
pub type SharedQueryFn = dyn Fn(&QueryRef<'_>, QueryRow, QblId) + Send + Sync;

/// The function a C program's queryable closure is called through ([`QueryableSink::Raw`]).
pub type RawQueryFn =
    unsafe fn(context: *mut core::ffi::c_void, query: &QueryRef<'_>, row: QueryRow);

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
/// function, its context and the session's word, the query and its row.
pub type CQueryMarshal = unsafe fn(
    call: crate::CCall,
    context: *mut core::ffi::c_void,
    session: &SessionWord,
    query: &QueryRef<'_>,
    row: QueryRow,
);

/// The marshal of a C queryable closure given no function: it calls nothing.
fn no_query_call(
    _call: crate::CCall,
    _context: *mut core::ffi::c_void,
    _session: &SessionWord,
    _query: &QueryRef<'_>,
    _row: QueryRow,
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
    /// `marshal(call, context, session, query, row)` for each query while `call` is given,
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

    /// A Rust program's closure, shared: called with the query, its row and the id of the
    /// queryable it is handed to.
    pub fn shared(call: impl Fn(&QueryRef<'_>, QueryRow, QblId) + Send + Sync + 'static) -> Self {
        Self::Shared(ManuallyDrop::new(Arc::new(call)))
    }

    /// Hand `query` to the callback, with `row`, the name its engine answers and keeps it by, and
    /// `queryable`, the id the queryable was declared under.
    pub fn call(&self, query: &QueryRef<'_>, row: QueryRow, queryable: QblId) {
        match self {
            // SAFETY: `Self::raw`'s contract: the call may be made from here, now.
            Self::Raw(raw) => unsafe { (raw.call)(raw.context, query, row) },
            // SAFETY: `Self::c`'s contract: the call may be made from here, now.
            Self::C(c) => unsafe {
                (c.plain.marshal)(c.plain.call, c.plain.context, &c.session, query, row)
            },
            Self::Shared(call) => call(query, row, queryable),
        }
    }
}

impl wz_session_core::callbacks::QueryableCallback for QueryableSink {
    #[inline]
    fn ask(
        &self,
        query: &impl wz_session_core::query_sink::ShownQuery,
        row: QueryRow,
        queryable: QblId,
    ) {
        self.call(&query.shown(), row, queryable);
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
/// its issue returned), whichever comes last ([`crate::SessionApi::issue_get`]). Called
/// through a shared borrow, from any thread and at any depth, as a subscriber's callback is
/// ([`crate::SubscriberSink`]).
pub enum ReplyCallback {
    /// A C program's closure: its function, its context and its drop, held as they are, with no
    /// heap ([`Self::raw`]).
    Raw(RawReplyCallback),
    /// A C program's closure as its ABI holds it, the get's own and no place's: its parts, called
    /// through the ABI's marshal and let go of as a subscriber's are ([`Self::c`]).
    C(ManuallyDrop<CReplyCallback>),
    /// A Rust program's closure, shared ([`Self::shared`]).
    Shared(SharedReplyCallback),
    /// A get of an owner the engine finds its gets by, with the tag its end hands back
    /// ([`Self::of_owner`]).
    Owned(OwnedReplyCallback),
}

/// Whom a get is asked for, which the query states (`QueryAsk::owner`) and the get's row keeps:
/// what [`crate::SessionApi::cancel_gets_of`] finds the gets it ends by.
pub use wz_session_core::query_parts::GetsOwner;

/// A Rust program's reply callback, as [`ReplyCallback::Shared`] shares it.
pub type SharedReplyFn = dyn Fn(&ReplyRef<'_>) + Send + Sync;

/// A Rust program's closure ([`ReplyCallback::shared`]).
pub struct SharedReplyCallback {
    call: ManuallyDrop<Arc<SharedReplyFn>>,
}

/// The parts of a C program's closure an engine calls ([`ReplyCallback::Raw`]).
pub struct RawReplyCallback {
    call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
    context: *mut core::ffi::c_void,
    drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    told: Option<unsafe fn(context: *mut core::ffi::c_void, end: GetOutcome)>,
    /// What the engine made of the get so far, for a callback told its end ([`ToldState`]).
    state: ToldState,
}

/// What an engine that tells a get's end made of the get, one of a closed set: not taken yet,
/// taken (its row stands), refused (the call that asked it answers an error), or ended with an
/// end ([`GetOutcome`]). A refusal is sticky: no end noted after it replaces it, so a get the call
/// answers an error for is told it was refused whatever became of the row the engine had begun.
/// The engine writes it under its own lock, so the reads and writes are never concurrent with one
/// another; it is atomic because the drop that tells it runs on any thread.
///
/// Beside it, whether an owner's get was handed an error ([`Self::heard`]), in a place of its own: the
/// call that hands it writes it, under no lock, and may run as the get's time ends it.
pub struct ToldState {
    made: core::sync::atomic::AtomicU8,
    erred: core::sync::atomic::AtomicBool,
}

/// [`ToldState`]: no engine took the get.
const UNACCEPTED: u8 = 0xfe;
/// [`ToldState`]: the engine took the get, which has not ended.
const ACCEPTED: u8 = 0xfd;
/// [`ToldState`]: the end was told ([`ToldState::tell`]).
const TOLD: u8 = 0xfc;

impl Default for ToldState {
    fn default() -> Self {
        Self::new()
    }
}

impl ToldState {
    /// A get no engine took yet.
    pub const fn new() -> Self {
        Self {
            made: core::sync::atomic::AtomicU8::new(UNACCEPTED),
            erred: core::sync::atomic::AtomicBool::new(false),
        }
    }

    fn read(&self) -> u8 {
        self.made.load(core::sync::atomic::Ordering::Acquire)
    }

    fn write(&self, state: u8) {
        self.made
            .store(state, core::sync::atomic::Ordering::Release);
    }

    /// `reply` is handed to an owner's get: an error says that its answerer has more to give than it
    /// did, so the get's answer is not whole ([`GetOutcome::HOLED`]).
    pub fn heard(&self, reply: &ReplyRef<'_>) {
        if reply.kind == wz_session_core::reply_sink::ReplyKind::Err {
            self.erred
                .store(true, core::sync::atomic::Ordering::Release);
        }
    }

    /// The engine took the get: one not taken is taken; any other is as it was.
    pub fn accept(&self) {
        if self.read() == UNACCEPTED {
            self.write(ACCEPTED);
        }
    }

    /// The get is refused: the call that asked it answers an error. Sticky: no end noted after
    /// it replaces it.
    pub fn refuse(&self) {
        self.write(GetOutcome::Refused.code());
    }

    /// The get ended `end`, unless it was refused.
    pub fn end(&self, end: GetOutcome) {
        if self.read() != GetOutcome::Refused.code() {
            self.write(end.code());
        }
    }

    /// The end told at the callback's drop: the end noted, or the refusal; a get taken and let go
    /// of with no end is told closed, as upstream's close lets go of the gets it still holds; one
    /// no engine took, and noted no end of, is refused, as the call that let it go answers an
    /// error. One that ended with an error among its replies is told that beside what else its answer
    /// came short of ([`Self::heard`]).
    pub fn told(&self) -> GetOutcome {
        match self.read() {
            UNACCEPTED => GetOutcome::Refused,
            ACCEPTED => GetOutcome::Closed,
            state => match GetOutcome::of(state).unwrap_or(GetOutcome::Closed) {
                end @ (GetOutcome::Answered | GetOutcome::Short(_))
                    if self.erred.load(core::sync::atomic::Ordering::Acquire) =>
                {
                    GetOutcome::Short(end.short().with(ShortOf::HOLED))
                }
                end => end,
            },
        }
    }

    /// The end for who tells it now ([`Self::told`]), once: `None` for each who asks after.
    pub fn tell(&self) -> Option<GetOutcome> {
        if self.read() == TOLD {
            return None;
        }
        let end = self.told();
        self.write(TOLD);
        Some(end)
    }
}

/// How a C program's reply closure held by its ABI is called ([`ReplyCallback::c`]): with its
/// function, its context and the reply.
pub type CReplyMarshal =
    unsafe fn(call: crate::CCall, context: *mut core::ffi::c_void, reply: &ReplyRef<'_>);

/// The marshal of a C reply closure given no function: it calls nothing.
fn no_reply_call(_call: crate::CCall, _context: *mut core::ffi::c_void, _reply: &ReplyRef<'_>) {}

/// A C program's reply closure as its ABI holds it ([`ReplyCallback::C`]): its parts.
pub struct CReplyCallback {
    plain: crate::PlainCallback<CReplyMarshal>,
}

/// How a get ended, as an engine that keeps it tells the get's callback
/// ([`ReplyCallback::note_end`]) as it retires the get, before it lets the callback go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetOutcome {
    /// Every leg of it is over with its Final, or it reached nobody.
    Answered,
    /// Its fan's token, or its owner ([`crate::SessionApi::cancel_gets_of`]), cancelled it.
    Cancelled,
    /// Its session closed under it.
    Closed,
    /// The call that asked it answered an error: it was refused, whatever became of a row the
    /// engine had begun for it ([`ReplyCallback::refuse`]).
    Refused,
    /// It is over, and what it was handed may not be all there is: every thing it came short of. An
    /// engine that keeps no more than the first of them names that.
    Short(ShortOf),
}

impl GetOutcome {
    /// Its deadline passed before its legs were over.
    pub const TIMED_OUT: Self = Self::Short(ShortOf::TIMED_OUT);
    /// No leg of it is left, and one went without its Final: its link ended.
    pub const CUT: Self = Self::Short(ShortOf::CUT);
    /// As [`Self::CUT`], a node not having been asked: its link did not take the request. To an owner
    /// that asks again ([`crate::GetsOwner::asks_again`]) a node whose link had no room for it is
    /// told so once there is some, among the legs its get ended with ([`LegLeft::Unasked`]).
    pub const UNASKED: Self = Self::Short(ShortOf::UNASKED);
    /// Every leg of it is over with its Final, and a reply of it was lost before that, or a message of a
    /// node it asked was, on a datagram link or in a group, or, to an owner of gets ([`MadeReply::of_owner`]), a node answered
    /// an error, which a program reads itself: what it was handed may not be all there is, and every
    /// node of it that answers stands yet.
    pub const HOLED: Self = Self::Short(ShortOf::HOLED);
    /// As [`Self::HOLED`], with a reply handed after what was lost last
    /// (`ReplyRef::after_loss`): nothing was lost past it.
    pub const HOLED_EARLIER: Self = Self::Short(ShortOf::HOLED_EARLIER);

    /// The end of a get no caller of its stopped, whose answer came short of `short`.
    pub const fn of_short(short: ShortOf) -> Self {
        if short.byte() == ShortOf::NONE.byte() {
            Self::Answered
        } else {
            Self::Short(short)
        }
    }

    /// What its answer came short of: nothing for one that was answered, or stopped.
    pub const fn short(self) -> ShortOf {
        match self {
            Self::Short(short) => short,
            _ => ShortOf::NONE,
        }
    }

    /// The byte the end is kept as, one of its own.
    pub const fn code(self) -> u8 {
        match self {
            Self::Answered => 0,
            Self::Cancelled => 1,
            Self::Closed => 2,
            Self::Refused => 3,
            Self::Short(short) => short.byte(),
        }
    }

    /// The end [`Self::code`] made `code` of, if any.
    const fn of(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Answered,
            1 => Self::Cancelled,
            2 => Self::Closed,
            3 => Self::Refused,
            _ => match ShortOf::of_byte(code) {
                Some(short) => Self::Short(short),
                None => return None,
            },
        })
    }
}

/// The parts of an owner's get an engine calls ([`ReplyCallback::Owned`]): the context its
/// functions are called with, and the caller's tag, which the get's row keeps and its end hands
/// back. The owner, which a cancellation of every get it asked finds the get by
/// ([`crate::SessionApi::cancel_gets_of`]), is the query's to state (`QueryAsk::owner`).
pub struct OwnedReplyCallback {
    call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
    context: *mut core::ffi::c_void,
    tag: u64,
    end: OwnerEnd,
    state: ToldState,
}

/// The end of an owner's get ([`ReplyCallback::of_owner`]): the owner's context, the tag the get's
/// row kept, how the get ended ([`ToldState::told`]), and the legs it ended with, which the owner
/// takes one at a time.
pub type OwnerEnd =
    unsafe fn(context: *mut core::ffi::c_void, tag: u64, end: GetOutcome, left: LegsLeft<'_>);

/// A node a get ended without the answer of ([`LegsLeft`]), by the leg the get still owed it. The node is
/// named by an engine that asks a get of one node by name, `None` where it does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegLeft {
    /// Its link had no room for the get, and has some since: it was asked nothing.
    Unasked(Option<SessionZid>),
    /// Its link had no room for the get to the get's deadline: it was asked nothing.
    Full(Option<SessionZid>),
    /// It was asked, and said no Final by the get's deadline.
    Silent(Option<SessionZid>),
    /// It is reached no more since the get ended.
    Gone,
}

wz_session_core::thin_fn_mut! {
    /// The legs a get ended with, one a call, `None` once each was told. A leg of no one node's, a group's
    /// or a router's on others' behalf, names none. Read once: each call says how the
    /// node stands now.
    pub struct LegsLeft: FnMut() -> Option<LegLeft>;
}

impl<'a> LegsLeft<'a> {
    /// Of a get that ended with none, or whose engine tells none.
    pub fn none() -> Self {
        let no_leg: &'a mut [u8; 0] = &mut [];
        Self::over(no_leg, |_| None)
    }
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
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
    ) -> Self {
        Self::Raw(RawReplyCallback {
            call,
            context,
            drop,
            told: None,
            state: ToldState::new(),
        })
    }

    /// [`Self::raw`], told how its get ended: `told` with `context` and the end, once, as the
    /// callback is let go of and before `drop`, by an engine that keeps how each get ended
    /// ([`crate::SessionApi::tells_get_ends`]): what the engine made of the get
    /// ([`Self::accept`], [`Self::refuse`], [`Self::note_end`]).
    ///
    /// # Safety
    /// As [`Self::raw`]'s; `told` is called where the callback is let go of, as `drop` is.
    pub unsafe fn raw_told(
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
        context: *mut core::ffi::c_void,
        drop: Option<unsafe fn(context: *mut core::ffi::c_void)>,
        told: unsafe fn(context: *mut core::ffi::c_void, end: GetOutcome),
    ) -> Self {
        Self::Raw(RawReplyCallback {
            call,
            context,
            drop,
            told: Some(told),
            state: ToldState::new(),
        })
    }

    /// A C program's closure as its ABI holds it, as a subscriber's
    /// ([`crate::SubscriberSink::c`]): `marshal(call, context, reply)` for each reply while `call`
    /// is given, `drop(context)` once at the get's end, and `then` after that drop. It is the
    /// get's own, so a get asked with it needs no place to hold its closure.
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::c`]'s.
    pub unsafe fn c(
        marshal: CReplyMarshal,
        call: Option<crate::CCall>,
        context: *mut core::ffi::c_void,
        drop: Option<crate::CDrop>,
        then: Option<crate::LetGo>,
    ) -> Self {
        Self::C(ManuallyDrop::new(CReplyCallback {
            plain: crate::PlainCallback::new(marshal, no_reply_call, call, context, drop, then),
        }))
    }

    /// A Rust program's closure, shared, asked for no owner.
    pub fn shared(call: impl Fn(&ReplyRef<'_>) + Send + Sync + 'static) -> Self {
        Self::Shared(SharedReplyCallback {
            call: ManuallyDrop::new(Arc::new(call)),
        })
    }

    /// A get of an owner: `call` with `context` for each reply, and `end` with `context`,
    /// `tag`, how the get ended and the legs it ended with once, at the get's end, which hands back the tag its row kept
    /// ([`Self::tell_end`], else as the callback is let go of). The query it is asked
    /// with states the owner (`QueryAsk::owner`), every get of which is ended at once by
    /// [`crate::SessionApi::cancel_gets_of`].
    ///
    /// # Safety
    /// As [`crate::SubscriberSink::raw`]'s.
    pub unsafe fn of_owner(
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
        context: *mut core::ffi::c_void,
        tag: u64,
        end: OwnerEnd,
    ) -> Self {
        Self::Owned(OwnedReplyCallback {
            call,
            context,
            tag,
            end,
            state: ToldState::new(),
        })
    }

    /// The context an owner's get ([`Self::of_owner`]) calls its functions with: the place of what
    /// handles its replies, which an engine keeps standing while the get does (a subscriber's
    /// column). `None` for any other form, whose context is the program's.
    pub fn owned_context(&self) -> Option<*const core::ffi::c_void> {
        match self {
            Self::Owned(owned) => Some(owned.context.cast_const()),
            _ => None,
        }
    }

    /// The engine took the get: its row stands, so a callback let go of with no end noted is
    /// told closed. Called under the engine's lock as the row is begun; nothing for a callback
    /// told no end ([`Self::raw_told`]).
    pub fn accept(&self) {
        if let Some(state) = self.told_state() {
            state.accept();
        }
    }

    /// The get is refused: the call that asked it answers an error. Sticky: no end noted after it
    /// replaces it. Called under the engine's lock, in the hold that decides the error, so no
    /// delivery that retires the get tells it another end.
    pub fn refuse(&self) {
        if let Some(state) = self.told_state() {
            state.refuse();
        }
    }

    /// Note how the get ended ([`Self::raw_told`]), told as the callback is let go of; nothing
    /// for one told no end, or one refused. The engine notes it under its lock as it retires the
    /// get, before the callback is let go of.
    pub fn note_end(&self, end: GetOutcome) {
        if let Some(state) = self.told_state() {
            state.end(end);
        }
    }

    /// Tell an owner's get ([`Self::of_owner`]) its end, with the legs it ended with: made by an engine
    /// that keeps them, once it noted the end and after the get's last call, before it lets the callback
    /// go, which then tells nothing. Nothing for any other form.
    pub fn tell_end(&self, left: LegsLeft<'_>) {
        if let Self::Owned(OwnedReplyCallback {
            context,
            tag,
            end,
            state,
            ..
        }) = self
        {
            if let Some(told) = state.tell() {
                // SAFETY: `Self::of_owner`'s contract: this is its one end, with the tag it kept.
                unsafe { end(*context, *tag, told, left) };
            }
        }
    }

    /// What a callback told its end keeps of the get ([`Self::raw_told`]).
    fn told_state(&self) -> Option<&ToldState> {
        match self {
            Self::Raw(RawReplyCallback {
                told: Some(_),
                state,
                ..
            })
            | Self::Owned(OwnedReplyCallback { state, .. }) => Some(state),
            _ => None,
        }
    }

    /// Hand `reply` to the callback.
    pub fn call(&self, reply: &ReplyRef<'_>) {
        match self {
            // SAFETY: `Self::raw`'s contract: the call may be made from here, now.
            Self::Raw(raw) => unsafe { (raw.call)(raw.context, reply) },
            // SAFETY: `Self::c`'s contract: the call may be made from here, now.
            Self::C(c) => unsafe { (c.plain.marshal)(c.plain.call, c.plain.context, reply) },
            Self::Shared(shared) => (shared.call)(reply),
            // SAFETY: `Self::of_owner`'s contract, as the raw form's.
            Self::Owned(owned) => unsafe {
                owned.state.heard(reply);
                (owned.call)(owned.context, reply)
            },
        }
    }
}

impl wz_session_core::callbacks::GetCallback for ReplyCallback {
    /// Each form reads the reply itself: as it lies when it is shown the timestamp or the reply
    /// carries none, else a reply of its own with no timestamp and every other part lent as it
    /// lies.
    #[inline]
    fn hand(&self, reply: &ReplyRef<'_>, shows_timestamp: bool) {
        if shows_timestamp || reply.timestamp.is_none() {
            self.call(reply);
        } else {
            self.call(&reply.without_timestamp());
        }
    }
}

/// What an engine asks of a get's callback past handing it a reply: the get's end as the engine
/// makes it ([`ReplyCallback::accept`], [`ReplyCallback::refuse`], [`ReplyCallback::note_end`]).
/// A set whose gets are told no end answers none and notes nothing.
pub trait PortReply: wz_session_core::callbacks::GetCallback {
    /// The context an owner's get ([`MadeReply::of_owner`]) calls its functions with, which an
    /// engine keeps standing while the get does; `None` for any other form.
    fn owned_context(&self) -> Option<*const core::ffi::c_void> {
        None
    }

    /// The engine took the get: its row stands.
    fn accept(&self) {}

    /// The get is refused: the call that asked it answers an error.
    fn refuse(&self) {}

    /// Note how the get ended, as the engine retires it.
    fn note_end(&self, end: GetOutcome) {
        let _ = end;
    }

    /// Tell an owner's get its end, with the legs it ended with ([`ReplyCallback::tell_end`]).
    fn tell_end(&self, left: LegsLeft<'_>) {
        let _ = left;
    }
}

impl PortReply for ReplyCallback {
    fn owned_context(&self) -> Option<*const core::ffi::c_void> {
        ReplyCallback::owned_context(self)
    }

    fn accept(&self) {
        ReplyCallback::accept(self);
    }

    fn refuse(&self) {
        ReplyCallback::refuse(self);
    }

    fn note_end(&self, end: GetOutcome) {
        ReplyCallback::note_end(self, end);
    }

    fn tell_end(&self, left: LegsLeft<'_>) {
        ReplyCallback::tell_end(self, left);
    }
}

// A set whose build asks no query names no get's callback.
impl PortReply for core::convert::Infallible {}

/// The get callback a plane over an engine makes itself, rather than take from a program: a get
/// of an owner the engine finds its gets by. What the advanced subscriber's host asks of its
/// engine's set, as [`crate::MadeSample`].
pub trait MadeReply: PortReply + Sized {
    /// A get of an owner whose functions are called with `context`, as
    /// [`ReplyCallback::of_owner`] makes it.
    ///
    /// # Safety
    /// [`ReplyCallback::of_owner`]'s.
    unsafe fn of_owner(
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
        context: *mut core::ffi::c_void,
        tag: u64,
        end: OwnerEnd,
    ) -> Self;
}

impl MadeReply for ReplyCallback {
    unsafe fn of_owner(
        call: unsafe fn(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>),
        context: *mut core::ffi::c_void,
        tag: u64,
        end: OwnerEnd,
    ) -> Self {
        // SAFETY: the caller's, which is this constructor's.
        unsafe { ReplyCallback::of_owner(call, context, tag, end) }
    }
}

impl Drop for ReplyCallback {
    // Out of line, every form's parts let go of here and nowhere else: each get's end carried
    // the match and the shared form's count.
    #[inline(never)]
    fn drop(&mut self) {
        match self {
            Self::Raw(raw) => {
                if let Some(told) = raw.told {
                    // SAFETY: `Self::raw_told`'s contract: told once, here, before the drop.
                    unsafe { told(raw.context, raw.state.told()) };
                }
                if let Some(drop) = raw.drop {
                    // SAFETY: `Self::raw`'s contract: this is its one drop, at the get's end.
                    unsafe { drop(raw.context) };
                }
            }
            // SAFETY: the parts are held in no other place and let go of here alone, once, as the
            // callback is; nothing reads them after.
            Self::C(c) => unsafe { ManuallyDrop::drop(c) },
            Self::Owned(_) => self.tell_end(LegsLeft::none()),
            // SAFETY: the count is held in no other place and let go of here alone, once, as the
            // callback is; nothing reads it after.
            Self::Shared(shared) => unsafe { ManuallyDrop::drop(&mut shared.call) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::sample::QosLevel;

    const QUERY: QueryRef<'static> = QueryRef::new(7, "demo/q", QosLevel::DEFAULT);

    /// The row a test hands a callback: generation `generation` of the query `QUERY` names.
    fn row(generation: u64) -> QueryRow {
        QueryRow { generation, rid: 7 }
    }

    #[derive(Default)]
    struct Counts {
        calls: AtomicUsize,
        /// The sum of the generations of the rows the callback was handed.
        generations: AtomicUsize,
        drops: AtomicUsize,
        released: AtomicUsize,
    }

    unsafe fn count_call(context: *mut c_void, query: &QueryRef<'_>, row: QueryRow) {
        let counts = &*(context as *const Counts);
        assert_eq!(query.keyexpr, "demo/q");
        assert_eq!(row.rid, query.rid, "the row of the query handed");
        counts.calls.fetch_add(1, Ordering::SeqCst);
        counts.generations.fetch_add(
            usize::try_from(row.generation).unwrap_or(usize::MAX),
            Ordering::SeqCst,
        );
    }

    /// A Rust closure, which reads the reply itself, is handed the session's reply when it is to
    /// see the timestamp and one with none when it is not, and the session's reply keeps its own.
    /// Turned red by `GetCallback::hand` handing the reply on without `shows_timestamp`.
    #[test]
    fn a_shared_reply_callback_sees_the_timestamp_only_when_it_is_shown() {
        use wz_session_core::callbacks::GetCallback;
        use wz_session_core::reply_sink::ReplyKind;
        let seen = Arc::new(AtomicUsize::new(2));
        let into = Arc::clone(&seen);
        let callback = ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            into.store(usize::from(reply.timestamp.is_some()), Ordering::SeqCst);
        });
        let reply = ReplyRef {
            timestamp: Some(wz_session_core::reply_stage::TimestampParts {
                time: 7,
                zid: &[1, 2],
            }),
            ..ReplyRef::new(1, "demo/stamp", ReplyKind::Put, b"p")
        };
        for shows in [false, true] {
            seen.store(2, Ordering::SeqCst);
            callback.hand(&reply, shows);
            assert_eq!(
                seen.load(Ordering::SeqCst),
                usize::from(shows),
                "shown {shows}"
            );
        }
        assert!(
            reply.timestamp.is_some(),
            "the session's reply keeps its own"
        );
    }

    unsafe fn count_drop(context: *mut c_void) {
        (*(context as *const Counts))
            .drops
            .fetch_add(1, Ordering::SeqCst);
    }

    /// A C program's queryable closure kept as one sink is called with each query's row, through a
    /// shared borrow, and its drop runs once, when the sink is let go. Turned red by a call that
    /// hands the closure another row than it was given, or a drop run while the sink is held.
    #[test]
    fn a_raw_row_sink_is_called_with_each_querys_row_and_dropped_once() {
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives the sink, and its counters may be touched from anywhere.
        let sink = unsafe { QueryableSink::raw(count_call, context, Some(count_drop)) };
        sink.call(&QUERY, row(1), 7);
        sink.call(&QUERY, row(2), 7);
        sink.call(&QUERY, row(4), 7);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 3);
        assert_eq!(counts.generations.load(Ordering::SeqCst), 7);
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
        query: &QueryRef<'_>,
        row: QueryRow,
    ) {
        assert_eq!(session.words()[1], 42, "the word the closure was held with");
        count_call(context, query, row);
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
    /// each query and its row; let go of, its drop runs once and the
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
        sink.call(&QUERY, row(1), 7);
        sink.call(&QUERY, row(2), 7);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 2);
        assert_eq!(counts.generations.load(Ordering::SeqCst), 3);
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

    unsafe fn ignore_reply(_context: *mut c_void, _reply: &ReplyRef<'_>) {}

    unsafe fn note_told(context: *mut c_void, end: GetOutcome) {
        let counts = &*(context as *const Counts);
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            0,
            "an end is told before the drop"
        );
        counts
            .calls
            .store(usize::from(end.code()) + 1, Ordering::SeqCst);
    }

    /// A callback made told is handed the end its engine notes, once, as it is let go of and
    /// before its drop; one made plain, and a Rust program's, are told nothing. Turned red by
    /// the drop not calling `told` with the noted end, or by `raw` making a callback that is told.
    #[test]
    fn a_reply_callback_made_told_is_handed_the_end_its_engine_notes() {
        let told = Counts::default();
        let context = &told as *const Counts as *mut c_void;
        // SAFETY: `told` outlives the callback, and its counters may be touched from anywhere.
        let callback =
            unsafe { ReplyCallback::raw_told(ignore_reply, context, Some(count_drop), note_told) };
        callback.accept();
        callback.note_end(GetOutcome::TIMED_OUT);
        assert_eq!(
            told.calls.load(Ordering::SeqCst),
            0,
            "CONTROL: the end is told as the callback is let go of"
        );
        drop(callback);
        assert_eq!(
            told.calls.load(Ordering::SeqCst),
            usize::from(GetOutcome::TIMED_OUT.code()) + 1
        );
        assert_eq!(told.drops.load(Ordering::SeqCst), 1);

        let plain = Counts::default();
        let context = &plain as *const Counts as *mut c_void;
        // SAFETY: as above.
        let callback = unsafe { ReplyCallback::raw(ignore_reply, context, Some(count_drop)) };
        callback.accept();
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

    /// The end a told callback is handed: what the engine made of its get, one of a closed set. A
    /// refusal outlives any end noted after it; a get taken and let go of with no end is told
    /// closed; one never taken, and noted no end of, is told it was refused, as the call that let it
    /// go answered an error. Turned red by `ToldState::end` replacing a refusal, or
    /// `ToldState::told` reading a taken get with no end as anything but closed, or an untaken one
    /// as anything but refused.
    #[test]
    fn a_told_callback_is_handed_its_refusal_or_its_end_or_closed() {
        let told_after = |make: &dyn Fn(&ReplyCallback)| {
            let told = Counts::default();
            let context = &told as *const Counts as *mut c_void;
            // SAFETY: `told` outlives the callback, and its counters may be touched from anywhere.
            let callback = unsafe {
                ReplyCallback::raw_told(ignore_reply, context, Some(count_drop), note_told)
            };
            make(&callback);
            drop(callback);
            assert_eq!(told.drops.load(Ordering::SeqCst), 1, "dropped once");
            GetOutcome::of(
                u8::try_from(told.calls.load(Ordering::SeqCst))
                    .unwrap_or(u8::MAX)
                    .wrapping_sub(1),
            )
        };
        assert_eq!(
            told_after(&|callback| {
                callback.accept();
                callback.refuse();
                callback.note_end(GetOutcome::Answered);
            }),
            Some(GetOutcome::Refused),
            "a refusal is sticky"
        );
        assert_eq!(
            told_after(&|callback| callback.refuse()),
            Some(GetOutcome::Refused),
            "a get refused before it was taken"
        );
        assert_eq!(
            told_after(&|callback| callback.accept()),
            Some(GetOutcome::Closed),
            "a get taken and let go of with no end, as upstream's close lets one go"
        );
        assert_eq!(
            told_after(&|callback| callback.note_end(GetOutcome::Answered)),
            Some(GetOutcome::Answered),
            "an end noted of a get never taken: one that reached nobody"
        );
        assert_eq!(
            told_after(&|_| {}),
            Some(GetOutcome::Refused),
            "a get no engine took, let go of by a call that answers an error"
        );
    }

    /// A reply of no content, for a callback that only counts what it is handed.
    const NO_REPLY: ReplyRef<'static> = ReplyRef::new(
        7,
        "demo/q",
        wz_session_core::reply_sink::ReplyKind::Put,
        b"",
    );

    unsafe fn count_reply(_call: crate::CCall, context: *mut c_void, reply: &ReplyRef<'_>) {
        assert_eq!(reply.keyexpr, "demo/q");
        (*(context as *const Counts))
            .calls
            .fetch_add(1, Ordering::SeqCst);
    }

    unsafe fn released_after_the_drop(at: *mut c_void) {
        let counts = &*(at as *const Counts);
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            1,
            "what is held with the closure goes after its drop"
        );
        counts.released.fetch_add(1, Ordering::SeqCst);
    }

    /// A C program's reply closure held by its ABI is called through its marshal with each reply
    /// and told no end; let go of, its drop runs once and what was held with it once after it. One
    /// given no function calls nothing and still lets go. Turned red by a call that skips the
    /// marshal, or a hold let go of before the drop, twice or never.
    #[test]
    fn a_c_reply_callback_calls_its_marshal_and_lets_its_hold_go_after_its_drop() {
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives the callback, and its counters may be touched from anywhere.
        let callback = unsafe {
            ReplyCallback::c(
                count_reply,
                Some(c_call),
                context,
                Some(c_drop),
                Some(crate::LetGo::new(released_after_the_drop, context)),
            )
        };
        callback.call(&NO_REPLY);
        callback.call(&NO_REPLY);
        callback.note_end(GetOutcome::Answered);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 2, "each reply, no end");
        assert_eq!(
            (
                counts.drops.load(Ordering::SeqCst),
                counts.released.load(Ordering::SeqCst)
            ),
            (0, 0),
            "held, not let go of"
        );
        drop(callback);
        assert_eq!(
            (
                counts.drops.load(Ordering::SeqCst),
                counts.released.load(Ordering::SeqCst)
            ),
            (1, 1)
        );

        let silent = Counts::default();
        let context = &silent as *const Counts as *mut c_void;
        // SAFETY: as above.
        let callback = unsafe { ReplyCallback::c(count_reply, None, context, Some(c_drop), None) };
        callback.call(&NO_REPLY);
        drop(callback);
        assert_eq!(
            silent.calls.load(Ordering::SeqCst),
            0,
            "no function, no call"
        );
        assert_eq!(silent.drops.load(Ordering::SeqCst), 1);
    }

    /// A get's callback lies in its engine's row of each pending get, so it is as large as its
    /// largest form, the C form, with at most one word more for the form's tag. Turned red by a
    /// form that grows the row past it.
    #[test]
    fn a_reply_callback_is_no_larger_than_its_c_form_and_a_tag() {
        assert!(
            core::mem::size_of::<ReplyCallback>()
                <= core::mem::size_of::<CReplyCallback>() + core::mem::size_of::<usize>()
        );
    }

    /// A Rust program's closure is called with the query, the row it is handed and the id of the
    /// queryable it is handed to. Turned red by a call that drops the id or hands another.
    #[test]
    fn a_shared_row_sink_reads_the_row_and_the_queryable_it_is_handed() {
        let generations = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&generations);
        let ids = Arc::new(AtomicUsize::new(0));
        let ids_seen = Arc::clone(&ids);
        let sink = QueryableSink::shared(move |query, row, queryable| {
            assert_eq!(query.rid, row.rid);
            seen.fetch_add(
                usize::try_from(row.generation).unwrap_or(usize::MAX),
                Ordering::SeqCst,
            );
            ids_seen.fetch_add(queryable as usize, Ordering::SeqCst);
        });
        sink.call(&QUERY, row(1), 7);
        sink.call(&QUERY, row(2), 9);
        assert_eq!(generations.load(Ordering::SeqCst), 3);
        assert_eq!(ids.load(Ordering::SeqCst), 16, "each call's queryable");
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
        let queryable = QueryableSink::shared(move |_query, _row, _queryable| {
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

        unsafe fn no_reply(_context: *mut c_void, _reply: &ReplyRef<'_>) {}
        unsafe fn ended(owner: *mut c_void, tag: u64, end: GetOutcome, mut left: LegsLeft<'_>) {
            assert_eq!(left.call(), None, "let go of with no leg told");
            assert_eq!(end, GetOutcome::CUT, "the end its engine noted");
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
        owned.accept();
        owned.note_end(GetOutcome::CUT);
        drop(owned);
        assert_eq!(
            counts.drops.load(Ordering::SeqCst),
            11,
            "the owner's end, with its tag"
        );
    }

    /// An owner's get handed an error is told that its answer is not whole, beside what else it came short
    /// of, its time or a lost link, and one its session's close ends is told that. Turned red by an error
    /// not noted (`ReplyCallback::call`), or by one told in place of another end or hidden by one
    /// (`ToldState::told`).
    #[test]
    fn an_owners_get_handed_an_error_is_told_its_answer_is_not_whole() {
        unsafe fn told(context: *mut c_void, _tag: u64, end: GetOutcome, _: LegsLeft<'_>) {
            (*(context as *const Counts))
                .calls
                .store(usize::from(end.code()), Ordering::SeqCst);
        }
        let err = ReplyRef::new(
            7,
            "",
            wz_session_core::reply_sink::ReplyKind::Err,
            b"no more of it",
        );
        let answered = Some(GetOutcome::Answered);
        let holed = |end: GetOutcome| GetOutcome::Short(end.short().with(ShortOf::HOLED));
        let (due, cut) = (GetOutcome::TIMED_OUT, GetOutcome::CUT);
        for (replies, noted, want) in [
            (&[&NO_REPLY][..], answered, GetOutcome::Answered),
            (&[&NO_REPLY, &err], answered, GetOutcome::HOLED),
            (&[&err, &NO_REPLY], answered, GetOutcome::HOLED),
            (&[&NO_REPLY], Some(due), due),
            (&[&err], Some(due), holed(due)),
            (&[&err], Some(cut), holed(cut)),
            (&[&err], Some(GetOutcome::HOLED_EARLIER), GetOutcome::HOLED),
            (&[&err], Some(GetOutcome::Cancelled), GetOutcome::Cancelled),
            (&[&err], None, GetOutcome::Closed),
        ] {
            let counts = Counts::default();
            let context = &counts as *const Counts as *mut c_void;
            // SAFETY: `counts` outlives the callback, and its counters may be touched from anywhere.
            let owned = unsafe { ReplyCallback::of_owner(ignore_reply, context, 1, told) };
            owned.accept();
            for reply in replies {
                owned.call(reply);
            }
            if let Some(end) = noted {
                owned.note_end(end);
            }
            drop(owned);
            assert_eq!(
                counts.calls.load(Ordering::SeqCst),
                usize::from(want.code())
            );
        }
    }

    /// An owner's get told its end is told the legs it ended with, each once, and is told no end again as
    /// its callback is let go of; a refused one is told that. A program's callback is told nothing so, and
    /// its own drop tells its end still. Turned red by a drop that tells an end told already
    /// (`ToldState::tell`), or by one that takes the legs from the end told first.
    #[test]
    fn an_owners_get_is_told_its_end_once_with_the_legs_left() {
        #[derive(Default)]
        struct Told {
            ends: Vec<(u64, GetOutcome)>,
            legs: Vec<LegLeft>,
        }
        unsafe fn told(context: *mut c_void, tag: u64, end: GetOutcome, mut left: LegsLeft<'_>) {
            let told = &mut *context.cast::<Told>();
            told.ends.push((tag, end));
            told.legs.extend(core::iter::from_fn(|| left.call()));
        }
        let node = SessionZid::new(&[7]).ok();
        let legs = [LegLeft::Unasked(node), LegLeft::Silent(None), LegLeft::Gone];
        for refused in [false, true] {
            let mut said = Told::default();
            let context = core::ptr::from_mut(&mut said).cast::<c_void>();
            // SAFETY: `said` outlives the callback, which calls its functions on this thread alone.
            let owned = unsafe { ReplyCallback::of_owner(ignore_reply, context, 3, told) };
            owned.accept();
            if refused {
                owned.refuse();
            }
            owned.note_end(GetOutcome::UNASKED);
            let mut from = legs.iter().copied();
            owned.tell_end(LegsLeft::new(&mut || from.next()));
            drop(owned);
            let end = if refused {
                GetOutcome::Refused
            } else {
                GetOutcome::UNASKED
            };
            assert_eq!(said.ends, [(3, end)]);
            assert_eq!(said.legs, legs);
        }

        unsafe fn raw_told(context: *mut c_void, _end: GetOutcome) {
            (*(context as *const Counts))
                .calls
                .fetch_add(1, Ordering::SeqCst);
        }
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives the callback, and its counters may be touched from anywhere.
        let raw = unsafe { ReplyCallback::raw_told(ignore_reply, context, None, raw_told) };
        raw.tell_end(LegsLeft::none());
        assert_eq!(counts.calls.load(Ordering::SeqCst), 0, "a program's");
        drop(raw);
        assert_eq!(counts.calls.load(Ordering::SeqCst), 1);
    }

    /// An owner's get calls its functions with its context, the one an engine holds a column by;
    /// no other form has one. Turned red by an owner's get that calls with another context, or a
    /// program's closure that names one.
    #[test]
    fn an_owners_get_calls_with_its_context() {
        unsafe fn counted(context: *mut c_void, _reply: &ReplyRef<'_>) {
            (*(context as *const Counts))
                .calls
                .fetch_add(1, Ordering::SeqCst);
        }
        unsafe fn no_end(_context: *mut c_void, _tag: u64, _end: GetOutcome, _: LegsLeft<'_>) {}
        let counts = Counts::default();
        let context = &counts as *const Counts as *mut c_void;
        // SAFETY: `counts` outlives the callback, and its counters may be touched from anywhere.
        let owned = unsafe { ReplyCallback::of_owner(counted, context, 1, no_end) };
        assert_eq!(owned.owned_context(), Some(context.cast_const()));
        owned.call(&NO_REPLY);
        assert_eq!(
            counts.calls.load(Ordering::SeqCst),
            1,
            "called with its context"
        );
        let shared = ReplyCallback::shared(|_| {});
        assert_eq!(shared.owned_context(), None, "a program's closure has none");
    }
}
