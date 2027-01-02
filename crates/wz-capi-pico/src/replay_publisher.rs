// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_replay_publisher_*`: the replay cache of a publisher, from C. The program records the
//! frames of one message as it sends them, into a ring per instance over its own storage; the
//! cache answers a query on the message's key plus the suffix the program states with what the
//! rings hold, oldest first, and, under the session's policy, holds the message's sends while it
//! answers.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `replay-cache` capability implies `unstable-api`. The ring, the
//! answer's order and the held sends are [`wz_session_core::replay_publisher`]'s; this file is
//! the pico ABI's names, result codes, queryable and ownership around it.
//!
//! # Policies
//!
//! Read from the snapshot of the session the cache is made on, once: `replay-reply-shape`
//! (`frame-per-sample`: one reply per frame as it was sent; `segmented`: each frame as the pieces
//! of the segment profile the serve door is given, every frame under the next transfer number)
//! and `replay-serve-holds-sends`.
//!
//! # Storage, session and publisher
//!
//! The rings are the program's storage, as long as `zext_replay_publisher_storage_size` answers, which the
//! cache writes when it is made and owns until it is dropped. Past the rings the same area holds
//! what the answers under way need, so an answer allocates nothing: the frames the rings gave up
//! before an answer sent them, the room its next frame is copied into, and the one the held sends
//! goes out from. The cache is bound to the session it is made on and to the publisher it
//! puts the message on; the program keeps both until it drops the cache, and drops the cache before
//! it undeclares the publisher or drops the session.
//!
//! # Threads
//!
//! One cache may be called from several threads, each door under its lock. A query is answered on
//! the thread the session hands it to: each frame is copied under the lock and its replies are sent
//! after it is let go. An answer is over once its final has left, which is after the queryable's
//! callback returned ([`zext_interface_after_answer`]), and that run is told whether the final left
//! behind the whole of it (`ZEXT_AFTER_ANSWER_CUT`).
//!
//! # What is put while a link is answered
//!
//! Each answer has a place of the state that stands for the link its query came by (`Lane`,
//! `ZEXT_AFTER_ANSWER_LINK`), from before its frames are read. A put is recorded, goes at once on the
//! program's publisher to every other link, and is owed to that one: the cache says which frames
//! ([`ReplayPublisher::next_owed`]), and the runs of the place put them there alone, at the pace of
//! the link and waiting for none of its room (`Shared::run_lane`). So whoever puts waits for no
//! link that is answered, and no link waits for another's. Under `replay-serve-holds-sends = on` they
//! go behind the final, so what a peer reads there is live; under `off` as soon as the link has room.
//! The place is let go of under the cache's lock once nothing is owed and no put is under way, so
//! none is sent twice and none is passed by.
//!
//! A query whose link cannot be told apart (one that came by a session's router, one of a build whose
//! answers end in their callbacks, or one past the places the storage paid for) is answered all the
//! same. What is put meanwhile is then held for every link under `on`, and goes out behind the last
//! such final (`Shared::release_held`), in a run that comes again for a link that had no room
//! (`ZEXT_AFTER_ANSWER_PUTS`).
//!
//! A frame that no link can take, or whose link is gone, is counted as given up.
//!
//! # An answer its link has no room for
//!
//! A reply made inside a callback is refused once the session holds all it may for the link. The
//! cache then keeps the query (`Kept`) and goes on with its answer each time the session has room
//! again, outside the callback, on the thread that found it. The answers under way are sent by one
//! thread at a time ([`AnswerLine`]), which leaves one whose link has no room and goes on with the next: a
//! requester that stops reading holds up its own answers and no other link's. An
//! answer that cannot be finished is given up (`Told::short`): its session tells the requester an
//! error and then the final, both kept for the link as any reply is, for as long as the link lives.
//! So is one that lags so far behind the program's records that the storage keeps its frames no
//! longer.
//! Each answer whose final did not leave behind the whole of it, the link that ended before it
//! included, is counted in `answers_short`.

use alloc::boxed::Box;
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, c_void, CStr};
use core::mem::{size_of, ManuallyDrop};
use core::ptr::{addr_of, addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::lent::Lent;
use wz_app_frame::segment_sender::{Cut, Rollover, SegmentSender, SplitError};
use wz_heap::kept::Shared as Counted;
use wz_heap::{heap_box, write_fields};
use wz_host_sync::{Instant, ThreadsMutexGuard};
use wz_session_core::policy::ReplayReplyShape;
use wz_session_core::replay_publisher::{
    each_answer, Admitted, Answer, AnswerLine, AnswerPlace, Arrives, CreateRefused, Dispatch,
    EveryFrameWent, Lanes, LinedUp, Next, NextAnswer, OfLink, Owed, Phase, RecordRefused,
    ReplayPublisher, SendKind, Shape, Waits, Within, MOST_ANSWERS,
};
use wz_session_core::try_sentence;

use crate::abi::{
    z_loaned_keyexpr_t, z_moved_bytes_t, z_owned_bytes_t, z_owned_string_t, z_view_keyexpr_t,
};
use crate::bytes::{z_bytes_copy_from_buf, z_bytes_move};
use crate::e2e::{
    bytes_arg, clear_refusal, keyexpr_text, locked, replay_facts, share_of, share_out, utf8_arg,
    ThreadsMutex,
};
use crate::ext_interface::{
    zext_after_answer_link_t, zext_after_answer_t, zext_interface_after_answer,
    zext_interface_declare_history_queryable, ZEXT_AFTER_ANSWER_AGAIN, ZEXT_AFTER_ANSWER_CUT,
    ZEXT_AFTER_ANSWER_ENDED, ZEXT_AFTER_ANSWER_LEFT, ZEXT_AFTER_ANSWER_LINE,
    ZEXT_AFTER_ANSWER_LINK, ZEXT_AFTER_ANSWER_OVER, ZEXT_AFTER_ANSWER_OVER_SHORT,
    ZEXT_AFTER_ANSWER_PUTS, ZEXT_AFTER_ANSWER_ROOM,
};
use crate::ffi::{guard_val, guarded, size_into};
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::piece_put::PiecePuts;
use crate::publication::{zext_send_report_t, ZEXT_SEND_REFUSED};
use crate::pubsub::z_loaned_publisher_t;
use crate::query::{
    z_closure_query, z_closure_query_move, z_loaned_query_t, z_owned_closure_query_t,
    z_owned_query_t, z_owned_queryable_t, z_query_clone, z_query_drop, z_query_keyexpr,
    z_query_loan, z_query_move, z_query_reply, z_queryable_move, z_undeclare_queryable,
};
use crate::refusal_slot::{refuse_document, tell_refusal};
use crate::replay_subscriber::quota_of_count;
use crate::result::{
    ZResult, ZEXT_ERR_BUSY, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::session::z_loaned_session_t;
use crate::sized::Out;

/// What a frame a publisher puts is.
pub type zext_replay_kind_t = u8;
/// A send of a message sent on a period: while sends are held for a link, it has only the latest of
/// its instance.
pub const ZEXT_REPLAY_SEND_PERIODIC: zext_replay_kind_t = 0;
/// A send of an event: a link sends are held for has each.
pub const ZEXT_REPLAY_SEND_EVENT: zext_replay_kind_t = 1;

/// What a put did.
pub type zext_replay_dispatch_t = u8;
/// The frame went out.
pub const ZEXT_REPLAY_SENT: zext_replay_dispatch_t = 0;
/// A periodic frame went out, but to a link that is answered, for which it is held.
pub const ZEXT_REPLAY_HELD: zext_replay_dispatch_t = 1;
/// The same, and an earlier one of its instance will not go to such a link.
pub const ZEXT_REPLAY_HELD_REPLACED: zext_replay_dispatch_t = 2;
/// An event frame went out, but to a link that is answered, for which it is held.
pub const ZEXT_REPLAY_DEFERRED: zext_replay_dispatch_t = 3;
/// The same, and the storage gave up an earlier one for it.
pub const ZEXT_REPLAY_DEFERRED_OVERWROTE: zext_replay_dispatch_t = 4;

/// Where a publisher's cache stands.
pub type zext_replay_serving_phase_t = u8;
/// No answer is in progress, and nothing held is waiting.
pub const ZEXT_REPLAY_SERVING_IDLE: zext_replay_serving_phase_t = 0;
/// An answer is in progress.
pub const ZEXT_REPLAY_SERVING_ANSWERING: zext_replay_serving_phase_t = 1;
/// The last answer ended and a link is owed frames still.
pub const ZEXT_REPLAY_SERVING_RELEASING: zext_replay_serving_phase_t = 2;

/// How a cache is laid out.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_replay_shape_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_in`).
    pub struct_size: usize,
    /// The longest frame the cache keeps, in bytes, at least 1.
    pub frame_max: usize,
    /// How many frames each instance's ring keeps, 1 to the session's `REPLAY_DEPTH_MAX`.
    pub depth: u32,
    /// How many instances the message has, at least 1.
    pub instances: u32,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid shape, which the doors
// refuse as one of no depth.
crate::sized_in::sized_in!(unsafe zext_replay_shape_t);

/// What a cache counted, written into a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_replay_publisher_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Frames recorded.
    pub recorded: u64,
    /// Event frames held for a link and given up, once for each such link: the storage had no place for one
    /// more, or the link was gone or refused it. One held for every link counts for each link it was to go
    /// to as it was put that is owed it behind no answer of its own.
    pub deferred_overwritten: u64,
    /// Periodic frames held for a link that did not go there, counted as an event's: replaced by a later
    /// one, or as those.
    pub periodic_replaced: u64,
    /// Answers begun.
    pub answers: u64,
    /// Answers over with no final behind the whole of them: given up for an error reply, or their
    /// link gone, or their session closed, before the final left. An answer past the 32 of a session
    /// waited for at once is counted where it was given up alone.
    pub answers_short: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_replay_publisher_counts_t, recorded) == 8);
    assert!(offset_of!(zext_replay_publisher_counts_t, answers) == 32);
    assert!(offset_of!(zext_replay_publisher_counts_t, answers_short) == 40);
    assert!(size_of::<zext_replay_publisher_counts_t>() == 48);
};

impl Default for zext_replay_publisher_counts_t {
    /// Nothing counted, in a struct of this build's size.
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: core::mem::size_of::<Self>(),
            recorded: 0,
            deferred_overwritten: 0,
            periodic_replaced: 0,
            answers: 0,
            answers_short: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_replay_publisher_counts_t);

/// How a cache serves, under `replay-reply-shape = segmented`: the segment profile and the
/// program's values of its fields (NUL-terminated JSON, BORROWED for the call), the transfer
/// number the first answered frame carries, and the size of a piece's chunk. Not read under
/// `frame-per-sample`.
///
/// Every frame answered after the first, in the same answer or a later one, carries the next
/// number: the answers are numbered on, not each from `first_transfer`, which the numbering goes
/// back to only past the largest number the field holds. A subscriber joins either way of
/// numbering alike (`wz_app_frame::replay_pieces`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_replay_serve_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    pub segment_profile: *const c_char,
    pub segment_values: *const c_char,
    pub chunk_bytes: usize,
    pub first_transfer: u64,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_replay_serve_options_t, segment_profile) == W);
    assert!(offset_of!(zext_replay_serve_options_t, segment_values) == 2 * W);
    assert!(offset_of!(zext_replay_serve_options_t, chunk_bytes) == 3 * W);
    assert!(offset_of!(zext_replay_serve_options_t, first_transfer) == 4 * W);
    assert!(size_of::<zext_replay_serve_options_t>() == 4 * W + 8);
};

impl Default for zext_replay_serve_options_t {
    /// No profile, no values, the first transfer 0 and no chunk, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            segment_profile: core::ptr::null(),
            segment_values: core::ptr::null(),
            first_transfer: 0,
            chunk_bytes: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the defaults.
crate::sized_in::sized_in!(unsafe zext_replay_serve_options_t);

/// An owned cache: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_replay_publisher_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned cache: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_replay_publisher_t {
    pub(crate) handle: *mut c_void,
}

/// A moved cache (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_replay_publisher_t {
    pub(crate) _this: zext_owned_replay_publisher_t,
}

/// What the queryable's callback and the doors share.
struct Shared {
    cache: ThreadsMutex<Cached>,
    /// The segment sender of a `segmented` answer, once the cache serves.
    segments: ThreadsMutex<Option<SegmentSender>>,
    /// The segment sender of the live sends under `segmented`, numbering its transfers apart from
    /// the answers', once the cache serves.
    live_segments: ThreadsMutex<Option<SegmentSender>>,
    /// How a live send is cut under `segmented`.
    cuts: ThreadsMutex<Cuts>,
    shape: ReplayReplyShape,
    /// The answers under way, and whether a thread sends them. Never held while a reply is sent.
    line: ThreadsMutex<AnswerLine<Kept>>,
    /// The region of the program's storage a frame is copied into as an answer sends it, held by the
    /// thread that sends them. No answer waits for its link's room with it held.
    turn: ThreadsMutex<&'static mut [u8]>,
    /// The number of the thread that sends the answers, 0 for none.
    answering: AtomicUsize,
    /// The room a frame a link is owed goes out from, held by the thread that sends them.
    release: ThreadsMutex<Release<'static>>,
    /// The number of the thread that sends what every link is owed, 0 for none: one that holds
    /// `release`.
    releasing: AtomicUsize,
    /// The run [`after_final`] ended for want of room on a link, so the next one is that run again.
    /// Written by those runs alone, of which a session has one at a time until it is through.
    comes_again: AtomicBool,
    /// The cache is dropped and its last sends ran out of time: what a link has no room for is given up.
    out_of_time: AtomicBool,
    /// What stands for the links of the answers at the first places, one each.
    lanes: Lanes<Lane>,
    /// The program's publisher, as its loan reads.
    publisher: z_loaned_publisher_t,
    /// What the session runs behind the final of each answer in progress whose link has no [`Lane`]
    /// ([`after_final`]), one for all of them; each holds a share of the state until it ran. Its `run`, `context` and `awaits`
    /// are written before the cache serves, and the rest is the session's, as of the four below.
    after: UnsafeCell<zext_after_answer_t>,
    /// The same for an answer given up, whose requester is told an error before the final.
    short: UnsafeCell<zext_after_answer_t>,
    /// What the session runs in its turn for what is held behind an answer it ran neither of those for
    /// ([`after_turn`]).
    held: UnsafeCell<zext_after_answer_t>,
    /// What gives up an answer whose link has a [`Lane`], which is told its end by that.
    gives_up: UnsafeCell<zext_after_answer_t>,
    /// What the session runs once a link has room to go on with its answer ([`after_room`]), one for
    /// every answer that waits.
    room: UnsafeCell<zext_after_answer_t>,
}

/// The cache, none once the program dropped it, so a query that comes after reads nothing of the
/// program's storage. Written where it stays, which an `Option` of it could not be.
#[repr(transparent)]
struct Cached(ReplayPublisher<'static>);

impl Cached {
    /// The cache `admitted` makes, behind a lock no thread holds, written whole at `at`.
    ///
    /// # Safety
    /// `at` is aligned and valid for a write of the lock, which is reached once this returned.
    unsafe fn write_locked(at: *mut ThreadsMutex<Self>, admitted: Admitted<'static>) {
        // SAFETY: the caller's; the value's place, which is that of the cache it is made of, is
        // written before the lock is reached.
        unsafe {
            let value = ThreadsMutex::init_lock_at(NonNull::new_unchecked(at));
            admitted.write_at(&mut *value.as_ptr().cast());
        }
    }

    fn as_ref(&self) -> Option<&ReplayPublisher<'static>> {
        self.0.stands().then_some(&self.0)
    }

    fn as_mut(&mut self) -> Option<&mut ReplayPublisher<'static>> {
        self.0.stands().then_some(&mut self.0)
    }
}

// SAFETY: the publisher's words are the handle of a publisher the program keeps declared while
// the cache lives, and a put through them is a door pico lets any thread call; everything else is
// behind a lock.
unsafe impl Send for Shared {}
// SAFETY: as for `Send`: the only fields read without a lock are the publisher's handle, which no
// door writes, what the session runs after an answer, which it writes under a lock of its own, and a
// lane, which the answer at its place writes before the session has it and its runs, one at a time,
// from then on.
unsafe impl Sync for Shared {}

/// How a live send is cut into pieces.
#[derive(Clone, Copy, Default)]
struct Cuts {
    /// The size of a piece's chunk.
    chunk: usize,
    /// The number the next frame sent carries. Apart from the splitters, one of which is held while a
    /// put waits for a link: the runs of a link's own take the next number then.
    next: u64,
}

/// What stands for the link of the answer at its place, from before the answer reads its first frame
/// until the link is owed nothing.
struct Lane {
    node: UnsafeCell<zext_after_answer_link_t>,
    /// The state as a share of it is handed out, one of which the node holds while it stands.
    shared: Cell<*mut c_void>,
    /// Its link had no room for the frame put last, which is to be put again first: where its pieces
    /// stopped, once some went.
    waits: Cell<Option<Option<Cut>>>,
}

impl Lane {
    fn new() -> Self {
        Self {
            node: UnsafeCell::new(zext_after_answer_link_t {
                after: awaiting(after_link, 0),
                publisher: core::ptr::null(),
                link: 0,
                report_or_thread: core::ptr::null_mut(),
                run_of: core::ptr::null_mut(),
                filter: 0,
                place: 0,
                state: 0,
                request: 0,
                passes_from: 0,
                gives_up: 0,
            }),
            shared: Cell::new(core::ptr::null_mut()),
            waits: Cell::new(None),
        }
    }

    /// What its node awaits, which the session writes too.
    fn awaits(&self) -> &AtomicU32 {
        // SAFETY: the word lies in the node, which this keeps, and is written as an atomic alone once
        // the session may have it.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.node.get()).after.awaits)) }
    }

    /// From which of the cache's numbers on its puts pass the link over, 0 for none: written with the
    /// cache locked, so a put recorded after it finds it.
    fn passes_from(&self) -> &AtomicU32 {
        // SAFETY: as [`Self::awaits`]'s.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.node.get()).passes_from)) }
    }

    /// How many of the frames its link is owed go there no more, which the session counts as lost on the
    /// link as the node is let go of.
    fn gives_up(&self) -> &AtomicU32 {
        // SAFETY: as [`Self::awaits`]'s.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.node.get()).gives_up)) }
    }

    /// Ask for one more run of the node, by a struct of its own: the node may be let go of, and stand
    /// for another answer, before the session looks for it, and says nothing of who asks. What that
    /// answer is run for then finds what it is owed, or nothing.
    fn call(&self, publisher: *const z_loaned_publisher_t) -> ZResult {
        let mut ask = zext_after_answer_link_t {
            after: awaiting(after_link, ZEXT_AFTER_ANSWER_AGAIN),
            publisher,
            link: 0,
            report_or_thread: core::ptr::null_mut(),
            run_of: core::ptr::null_mut(),
            filter: 0,
            place: 0,
            state: 0,
            request: 0,
            passes_from: 0,
            gives_up: 0,
        };
        ask.after.context = self.node.get().cast();
        // SAFETY: a struct of this call, that names a node of a lane and a publisher the program keeps
        // declared until the cache is dropped.
        unsafe { zext_interface_after_answer(core::ptr::null(), addr_of_mut!(ask).cast()) }
    }

    /// Let go of the node, in its run or as the cache goes: the link is passed over for it no more.
    fn let_go(&self) -> ZResult {
        // That bit alone, as the rest is the session's too.
        self.awaits()
            .fetch_and(!ZEXT_AFTER_ANSWER_LINK, Ordering::Relaxed);
        // SAFETY: a node of a lane, whose publisher the program keeps declared until the cache is
        // dropped.
        unsafe { zext_interface_after_answer(core::ptr::null(), self.node.get().cast()) }
    }
}

/// The region of the program's storage a frame a link is owed is copied into as it goes out.
struct Release<'a> {
    room: &'a mut [u8],
    /// [`Lane::waits`], of the frame every link is owed.
    waits: Option<Option<Cut>>,
    /// [`Refused::untried`], of what waits.
    untried: bool,
}

/// Why a frame went out no further.
struct Refused {
    code: ZResult,
    /// Where the pieces of the frame stopped; none of a whole frame, or of one not begun.
    cut: Option<Cut>,
    /// The session asked no link to take the put it refused, for the sake of what is asked of it
    /// meanwhile, and so no link has any of that put.
    untried: bool,
}

/// Who puts what every link is owed.
enum Sends {
    /// A run that comes again where a link has no room.
    Run,
    /// A call of the program.
    Call,
    /// The drop of the cache, from when on.
    Last(Instant),
}

/// How long the puts of a drop may wait for the links' room, all of them together, but for the one
/// that waits as this ends.
const LAST_SENDS_MS: u128 = 1_000;

/// How long past that a drop waits for another thread's run to give up what is left.
const LAST_RUNS_MS: u128 = 50;

/// A query kept past its callback: its final leaves once this lets go of it, which it does for a
/// [`Settled`] alone, so none leaves as an answer's that was given up without the session told so.
/// One dropped is kept for good, and its requester waits out its get.
struct Kept(z_owned_query_t);

impl Kept {
    /// Keep `query`; `None` where the session keeps no other.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn of(query: *const z_loaned_query_t) -> Option<Self> {
        // All zero is the gravestone.
        let mut kept: z_owned_query_t = core::mem::zeroed();
        (crate::ffi::aside(|| z_query_clone(&mut kept, query)) == Z_OK).then_some(Self(kept))
    }

    /// [`Self::of`], with what the callback `query` was handed to lets go of it for.
    ///
    /// # Safety
    /// As [`Self::of`]'s.
    unsafe fn settled(query: *const z_loaned_query_t) -> Option<(Self, Settled)> {
        let kept = Self::of(query)?;
        let settled = Settled::kept(&kept);
        Some((kept, settled))
    }

    fn loan(&self) -> *const z_loaned_query_t {
        // SAFETY: a query this holds.
        unsafe { z_query_loan(&self.0) }
    }

    /// This query by name alone: a copy of its value, which holds nothing.
    fn name(&self) -> z_owned_query_t {
        // SAFETY: an owned query's bytes, of which one copy is let go of ([`Self::let_go`]).
        unsafe { core::ptr::read(&self.0) }
    }

    /// Have this query name `next` for the line it waits in, and answer the one it named: none as it was
    /// kept, and none is the gravestone.
    fn names(&self, mut next: z_owned_query_t) -> z_owned_query_t {
        let mut ask = zext_after_answer_t {
            run: None,
            context: addr_of_mut!(next).cast(),
            next: core::ptr::null_mut(),
            waits: 0,
            awaits: ZEXT_AFTER_ANSWER_LINE,
        };
        // SAFETY: a query this line alone has kept, copied as it came from the one its callback was lent,
        // and a struct and a query's storage of this frame.
        let code = crate::ffi::aside(|| unsafe {
            zext_interface_after_answer(self.loan(), addr_of_mut!(ask))
        });
        debug_assert_eq!(code, Z_OK, "a kept query names another");
        next
    }

    /// Whether the two name one query, whose key lies in it.
    fn is(&self, other: &Self) -> bool {
        // SAFETY: two kept queries.
        unsafe { z_query_keyexpr(self.loan()) == z_query_keyexpr(other.loan()) }
    }

    fn let_go(mut self, _settled: Settled) {
        // SAFETY: a query this holds, let go of once.
        unsafe { z_query_drop(z_query_move(&mut self.0)) };
    }
}

impl Waits for Kept {
    fn behind(self, last: Option<Self>) -> Self {
        // The last names the first: alone, itself.
        let first = last.map_or_else(|| self.name(), |last| last.names(self.name()));
        self.names(first);
        self
    }

    fn first_of(last: Self) -> (Self, Option<Self>) {
        // SAFETY: all zero is the gravestone.
        let none = || unsafe { core::mem::zeroed::<z_owned_query_t>() };
        // The last names the first, and that the second or, where it is the last but one, the last: each
        // of them lined up by `behind`, so held by its line alone, and by this name from here on.
        let first = Self(last.names(none()));
        if first.is(&last) {
            return (last, None);
        }
        last.names(first.names(none()));
        (first, Some(last))
    }
}

/// Where the pieces of an answer's next frame stopped, as its row keeps it.
fn within(cut: Option<Cut>) -> Within {
    cut.map_or(Within::default(), |cut| Within {
        transfer: cut.transfer,
        // The pieces of a frame, which has fewer than 2^32 bytes.
        pieces: cut.sent as u32,
    })
}

/// [`within`], read back.
fn cut_of(within: Within) -> Option<Cut> {
    (within.pieces != 0).then_some(Cut {
        transfer: within.transfer,
        sent: within.pieces as usize,
    })
}

/// What ends an answer. Made by the constructors of this module alone, so an answer that was cut has
/// no value to end as a whole one by.
mod told {
    use super::*;

    /// What the requester of an answer is told of its end, which ends the answer ([`Shared::end`]).
    pub(super) struct Told {
        whole: bool,
    }

    /// What this hold of a query is let go of for: a callback that returns, or a [`Kept`].
    #[must_use]
    pub(super) struct Settled(());

    impl Settled {
        /// The answer was ended as `_told` says.
        pub(super) fn ended(_told: Told) -> Self {
            Self(())
        }

        /// The query is kept, and its final waits for that to be let go of.
        pub(super) fn kept(_by: &Kept) -> Self {
            Self(())
        }
    }

    impl Told {
        /// Every frame of the answer went, which the final alone says.
        pub(super) fn whole(_went: &EveryFrameWent) -> Self {
            Self { whole: true }
        }

        /// The answer is given up, which the session says by an error before the final.
        pub(super) fn short() -> Self {
            Self { whole: false }
        }

        /// Whether every frame went.
        pub(super) fn is_whole(&self) -> bool {
            self.whole
        }
    }
}
use told::{Settled, Told};

/// Why a frame did not go whole.
enum Stop {
    /// The session refused a reply; the pieces of the frame stopped at the cut.
    Refused(Option<Cut>),
    /// The frame can never go: the program dropped the cache, or no splitter takes the frame.
    Never,
}

/// What the handle's rows hold of the answers beside their queries.
const IN_THE_ROWS: usize = size_of::<AnswerLine<Kept>>()
    .saturating_sub(MOST_ANSWERS * size_of::<Option<Kept>>())
    .saturating_add(size_of::<[OfLink; MOST_ANSWERS]>());

/// The fewest links a cache keeps apart, however small its frames.
const LINKS_LEAST: usize = 4;

/// What a cache has beside its rings and the two rooms its frames go out from.
struct Beside {
    /// How many links that are answered it keeps apart.
    links: usize,
    /// The bytes of storage for the frames that left their rings.
    kept: usize,
}

/// What a cache of `shape` has beside its rings; `None` when the count overflows.
///
/// What is kept is a frame that a record took the place of before an answer sent it: a frame and a
/// word for each ring cell but one, which is the most one answer needs. As much again for
/// each instance and for half a ring pays for the links kept apart, each owed frames of its own, and
/// what that leaves keeps those. What the handle holds of the answers and the links is taken off.
fn beside_of(shape: &Shape) -> Option<Beside> {
    let cells = shape.instances.checked_mul(shape.depth)?;
    let owed = shape.instances.checked_add(shape.depth / 2)?;
    let each = shape.frame_max.checked_add(size_of::<usize>())?;
    let for_links = owed.checked_mul(each)?;
    let links = for_links.checked_div(size_of::<Lane>())?;
    let links = links.clamp(LINKS_LEAST, MOST_ANSWERS);
    let kept = cells
        .checked_sub(1)?
        .checked_mul(each)?
        .checked_add(for_links)?;
    let in_the_handle = links
        .checked_mul(size_of::<Lane>())?
        .checked_add(IN_THE_ROWS)?;
    Some(Beside {
        links,
        kept: kept.saturating_sub(in_the_handle).max(shape.kept_cell()),
    })
}

/// The bytes of storage a cache of `shape` takes: the rings, what is kept of them for the answers
/// under way and the links that are owed them ([`beside_of`]), and two frames' room at the end, one an
/// answer's frame is copied into as it goes and one a frame a link is owed is; `None` when the count
/// overflows. The replies and the puts go out after the cache's lock is let go, while a record may
/// write the rings.
///
/// zenoh-pico answers its cache one query at a time: one outbox for each cache, held for the whole
/// answer (`vendor/zenoh-pico/src/collections/advanced_cache.c` @
/// `res = _z_mutex_lock(&cache->_outbox_mutex);`), so a requester that reads nothing holds up the
/// others'. zenoh-ext replies under a read lock of its cache
/// (`zenoh-ext/src/advanced_cache.rs` @ `if let Ok(queue) = cache.read() {`): its answers run side
/// by side, and a send waits for them to end before it is cached.
fn storage_bytes_of(shape: &Shape) -> Option<usize> {
    shape
        .storage_bytes()?
        .checked_add(beside_of(shape)?.kept)?
        .checked_add(shape.frame_max.checked_mul(2)?)
}

/// Behind a handle: the shared state, the session it was made on, and the queryable once it
/// serves.
struct Handle {
    shared: Counted<Shared>,
    session: z_loaned_session_t,
    queryable: ThreadsMutex<Option<z_owned_queryable_t>>,
}

impl zext_owned_replay_publisher_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }
}

/// The handle behind a loaned cache; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned cache of this library.
unsafe fn handle_of<'a>(this_: *const zext_loaned_replay_publisher_t) -> Option<&'a Handle> {
    if this_.is_null() {
        return None;
    }
    let handle = (*this_).handle;
    if handle.is_null() {
        return None;
    }
    Some(&*handle.cast::<Handle>())
}

/// The shape a C shape names.
fn shape_of(shape: &zext_replay_shape_t) -> Shape {
    Shape {
        depth: shape.depth as usize,
        instances: shape.instances as usize,
        frame_max: shape.frame_max,
    }
}

/// The text of a refusal to make a cache of a shape; `None` for storage short of it, which its own
/// code says.
fn create_text(refusal: CreateRefused) -> Option<&'static CStr> {
    Some(match refusal {
        CreateRefused::DepthOutOfRange => c"depth: 1 to the session's REPLAY_DEPTH_MAX",
        CreateRefused::NoInstance => c"instances: at least 1",
        CreateRefused::FrameMaxOutOfRange => c"frame_max: at least 1 and below 2^32 - 1",
        CreateRefused::TooLarge => c"the shape's storage does not fit the address space",
        CreateRefused::StorageShort => return None,
    })
}

/// The code of a refusal to record.
fn record_code(refusal: RecordRefused) -> ZResult {
    match refusal {
        RecordRefused::NoSuchInstance | RecordRefused::FrameTooLong => Z_EINVAL,
    }
}

/// The C form of what a send did.
fn dispatch_code(dispatch: Dispatch) -> zext_replay_dispatch_t {
    match dispatch {
        Dispatch::Now => ZEXT_REPLAY_SENT,
        Dispatch::Held { replaced: false } => ZEXT_REPLAY_HELD,
        Dispatch::Held { replaced: true } => ZEXT_REPLAY_HELD_REPLACED,
        Dispatch::Deferred { overwrote: false } => ZEXT_REPLAY_DEFERRED,
        Dispatch::Deferred { overwrote: true } => ZEXT_REPLAY_DEFERRED_OVERWROTE,
    }
}

/// The C form of a phase.
fn phase_code(phase: Phase) -> zext_replay_serving_phase_t {
    match phase {
        Phase::Idle => ZEXT_REPLAY_SERVING_IDLE,
        Phase::Serving => ZEXT_REPLAY_SERVING_ANSWERING,
        Phase::Releasing => ZEXT_REPLAY_SERVING_RELEASING,
    }
}

/// Put `payload` on `publisher`, passing over each link a lane stands for from the number `as_of` or an
/// earlier one on ([`Lane::passes_from`]), which its runs send what the cache keeps of it. What the
/// program puts on the publisher by itself goes to every link.
///
/// # Safety
/// `publisher` is a live loan, and `payload` a moved payload, consumed on every path.
unsafe fn put_left(
    publisher: *const z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    as_of: u32,
    report: *mut zext_send_report_t,
) -> ZResult {
    let mut put = zext_after_answer_link_t {
        after: zext_after_answer_t {
            run: None,
            context: payload.cast(),
            next: core::ptr::null_mut(),
            waits: 0,
            awaits: ZEXT_AFTER_ANSWER_LEFT,
        },
        publisher,
        link: as_of.into(),
        report_or_thread: report.cast(),
        run_of: core::ptr::null_mut(),
        filter: 0,
        place: 0,
        state: 0,
        request: 0,
        passes_from: 0,
        gives_up: 0,
    };
    // The code is one put's of several, which the cache answers for as a whole.
    crate::ffi::step(|| zext_interface_after_answer(core::ptr::null(), addr_of_mut!(put).cast()))
}

/// Copy `bytes` into an owned payload, moved into `put`.
///
/// # Safety
/// `put` is a door that consumes the moved payload on every path.
unsafe fn with_payload(bytes: &[u8], put: impl FnOnce(*mut z_moved_bytes_t) -> ZResult) -> ZResult {
    // All zero is the gravestone.
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    let copied =
        crate::ffi::step(|| z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len()));
    if copied != Z_OK {
        return copied;
    }
    put(z_bytes_move(&mut payload))
}

impl Shared {
    /// Whether the cache's session answers in pieces (`replay-reply-shape`), as its core stated it.
    fn is_segmented(&self) -> bool {
        self.shape == ReplayReplyShape::Segmented
    }

    /// The splitter `of`, locked, under `segmented`.
    fn pieces<'m>(
        &self,
        of: &'m ThreadsMutex<Option<SegmentSender>>,
    ) -> Option<ThreadsMutexGuard<'m, Option<SegmentSender>>> {
        self.is_segmented().then(|| locked(of))
    }

    /// [`Self::put_by`] of a put that may wait for a link.
    fn put(
        &self,
        frame: &[u8],
        cut: Option<Cut>,
        held: bool,
        as_of: u32,
    ) -> Result<ZResult, Refused> {
        let mut live = self.pieces(&self.live_segments);
        self.put_by(live.as_deref_mut(), frame, cut, held, as_of)
    }

    /// Put `frame` on the program's publisher: as it is under `frame-per-sample`, as the pieces the
    /// splitter `by` cuts under `segmented`, from `cut` on. What the puts answer: `Z_OK`, or the code
    /// of the first one a peer missed that another took (`crate::piece_put`). A `held` frame lies in
    /// the program's storage, which nothing is read of once a callback of one of its puts dropped the
    /// cache. `as_of` is what links every piece passes over ([`put_left`]); a put of a lane's run goes to
    /// that lane's link whatever it says.
    fn put_by(
        &self,
        by: Option<&mut Option<SegmentSender>>,
        frame: &[u8],
        cut: Option<Cut>,
        held: bool,
        as_of: u32,
    ) -> Result<ZResult, Refused> {
        let pieces = PiecePuts::new();
        let untried = Cell::new(false);
        let refused = |code, cut| Refused {
            code,
            cut,
            untried: untried.get(),
        };
        let put_one = |bytes: &[u8]| -> Result<(), ZResult> {
            let mut put = Ok(());
            // SAFETY: the program keeps its publisher declared while the cache lives (the module
            // doc), and the put consumes the payload on every path.
            let copied = unsafe {
                with_payload(bytes, |payload| {
                    put = pieces.put_by(|report| {
                        let code = put_left(&self.publisher, payload, as_of, report);
                        untried.set((*report).outcome == ZEXT_SEND_REFUSED);
                        code
                    });
                    Z_OK
                })
            };
            if copied != Z_OK {
                return Err(copied);
            }
            put?;
            if held && self.is_gone() {
                return Err(Z_EINVAL);
            }
            Ok(())
        };
        let Some(sender) = by else {
            return match put_one(frame) {
                Ok(()) => Ok(pieces.answer(Z_OK)),
                Err(code) => Err(refused(code, None)),
            };
        };
        let sender = sender.as_mut().ok_or_else(|| refused(Z_EINVAL, None))?;
        let (chunk, cut) = {
            let mut cuts = locked(&self.cuts);
            let begun = cut.map_or_else(
                || {
                    sender.admit(frame, cuts.chunk).ok()?;
                    let transfer = cuts.next;
                    cuts.next = sender.number_after(transfer)?;
                    Some(Cut { transfer, sent: 0 })
                },
                Some,
            );
            (cuts.chunk, begun.ok_or_else(|| refused(Z_EINVAL, None))?)
        };
        match sender.split_rest(frame, chunk, cut, put_one) {
            Ok(_) => Ok(pieces.answer(Z_OK)),
            Err(SplitError::Emit {
                error,
                transfer,
                sent,
                ..
            }) => Err(refused(error, Some(Cut { transfer, sent }))),
            Err(SplitError::Refused(_)) => Err(refused(Z_EINVAL, None)),
        }
    }

    /// To how many links a put of the publisher would go, the links a lane passes over from the number
    /// `as_of` on not among them: none once its session is gone.
    fn reaches(&self, as_of: u32) -> u32 {
        // SAFETY: the program keeps its publisher declared while the cache lives (the module doc).
        let handle = unsafe { crate::write_filter::filtered_at(addr_of!(self.publisher).cast()) };
        let Some((engine, handle)) = handle.and_then(|handle| Some((handle.engine()?, handle)))
        else {
            return 0;
        };
        let left_by = wz_capi_port::LeftPut::of(addr_of!(self.publisher).cast(), as_of);
        wz_capi_port::SessionApi::links_a_put_reaches(&*engine, handle.entity().id(), left_by)
    }

    /// Whether a send can go out in the shape the cache answers in: always under
    /// `frame-per-sample`, and under `segmented` once the cache serves and has its pieces' profile.
    fn can_send(&self) -> bool {
        !self.is_segmented() || locked(&self.live_segments).is_some()
    }

    /// The answer to `query`, which has no lane, is over, `cut` or not, and the session runs nothing
    /// behind its end: end it here, and when it was the last have a run send what every link is owed
    /// ([`after_turn`]), by ordinary puts where the session makes none.
    ///
    /// # Safety
    /// As [`Self::runs_after`]'s.
    unsafe fn end_answer(&self, query: *const z_loaned_query_t, cut: bool) {
        self.count_answer_over(cut);
        let owes = locked(&self.cache)
            .as_ref()
            .is_some_and(|cache| cache.is_due_to_all());
        // Refused as kept already: the run to come finds this answer over.
        if owes && !matches!(self.runs_after(query, self.held.get()), Z_OK | Z_EINVAL) {
            self.release_held(false);
        }
        self.ask_due();
    }

    /// End one such answer in the cache, counted as short where it was `cut`.
    fn count_answer_over(&self, cut: bool) {
        if let Some(cache) = locked(&self.cache).as_mut() {
            cache.end_answer(cut);
        }
    }

    /// The run of [`after_final`] and [`after_short`]: end the answer, `cut` or not, and when it was
    /// the last, send what every link is owed; whether the run comes again. One that comes again ended
    /// its answer already, and goes on with the frame it stopped at.
    fn run_after_final(&self, cut: bool) -> bool {
        if !self.comes_again.swap(false, Ordering::Relaxed) {
            self.count_answer_over(cut);
        }
        let comes = self.release_held(true);
        self.comes_again.store(comes, Ordering::Relaxed);
        comes
    }

    /// Send what every link is owed, oldest first, until nothing is left. The cache's lock is let go
    /// for each put, so a send in between is held behind what is still waiting. One thread at a time
    /// sends: one that finds another at it, or itself at it inside one of its own puts, leaves the
    /// rest to it, which looks once more when it is through. `in_run` says the puts are a run's of a
    /// node that puts (`ZEXT_AFTER_ANSWER_PUTS`): `true` where a link had no room, the run then coming
    /// again.
    fn release_held(&self, in_run: bool) -> bool {
        let thread = wz_host_sync::current_thread();
        loop {
            let owes = locked(&self.cache)
                .as_ref()
                .is_some_and(|cache| cache.is_due_to_all());
            if !owes || self.releasing.load(Ordering::Acquire) == thread {
                return false;
            }
            let Some(mut release) = self.release.try_lock() else {
                return false;
            };
            if !in_run && release.waits.is_some() {
                // The run that comes again knows which links have the frame already.
                return false;
            }
            let by = if in_run { Sends::Run } else { Sends::Call };
            if self.send_held(&mut release, by, thread) {
                return true;
            }
            if in_run {
                // Behind this run, not in it, so with the room held no other takes it for a drop's.
                self.ask_due();
            }
        }
    }

    /// Put each frame every link is owed, as [`Self::release_held`] says, by `thread`, the calling
    /// one. A frame no link takes is given up, and counted. The last sends put what some links may have
    /// taken in a run on none again, as only that run sends it to the rest alone: a whole frame, or a
    /// piece, which the pieces behind it follow. What a run was refused untried no link has, and they put
    /// it.
    fn send_held(&self, release: &mut Release<'_>, by: Sends, thread: usize) -> bool {
        self.releasing.store(thread, Ordering::Release);
        let comes = loop {
            let next = match locked(&self.cache).as_mut() {
                Some(cache) => cache.next_owed(Owed::All, release.room),
                None => None,
            };
            let Some(next) = next else {
                break false;
            };
            let waited = release.waits.take().filter(|_| next.again);
            let untried = waited.is_some() && release.untried;
            let cut = waited.flatten();
            let last = next.again && matches!(by, Sends::Last(_)) && !untried;
            let gives_up = last && cut.is_none();
            let cut = cut.map(|cut| Cut {
                sent: cut.sent.saturating_add(usize::from(last)),
                ..cut
            });
            let frame = release.room.get(..next.len).unwrap_or_default();
            let put = if gives_up {
                Err(Refused {
                    code: Z_EINVAL,
                    cut: None,
                    untried: false,
                })
            } else {
                self.put(frame, cut, true, next.as_of)
            };
            if let (Err(refused), Sends::Run, false) = (&put, &by, self.is_gone()) {
                if refused.code == ZEXT_ERR_BUSY {
                    release.waits = Some(refused.cut);
                    release.untried = refused.untried;
                    break true;
                }
            }
            if let Some(cache) = locked(&self.cache).as_mut() {
                cache.owed_went(Owed::All, &next, put.is_ok());
            }
            if let (Err(_), Sends::Last(from)) = (&put, &by) {
                if !gives_up && from.elapsed().as_millis() >= LAST_SENDS_MS {
                    break false;
                }
            }
        };
        self.releasing.store(0, Ordering::Release);
        comes
    }

    /// Ask for a run of each lane whose link has something to be sent, or is to be passed over no
    /// more. Made on this thread before this returns where no run is under way.
    fn ask_due(&self) {
        let due = locked(&self.cache).as_ref().map_or(0, |cache| cache.due());
        for answer in each_answer(due) {
            if let Some(lane) = self.lanes.get(answer) {
                // Refused where the link went meanwhile, whose last run says so.
                let _ = lane.call(&self.publisher);
            }
        }
    }

    /// A run of `lane`, at the place `answer`: tell the cache of the end of the answer, put what the
    /// link is owed until it has no room, and let go of the lane once nothing is left. Whether the
    /// lane was let go of, by this or by the session, whose last run this is then.
    fn run_lane(&self, lane: &Lane, answer: Answer) -> bool {
        {
            let mut cache = locked(&self.cache);
            let Some(cache) = cache.as_mut() else {
                lane.let_go();
                return true;
            };
            let awaits = lane.awaits().load(Ordering::Relaxed);
            if awaits & ZEXT_AFTER_ANSWER_LINK == 0 {
                // Said before its place is free: the answer that has it next may begin in this run.
                lane.let_go();
                cache.link_gone(answer);
                return true;
            }
            if awaits & ZEXT_AFTER_ANSWER_ENDED != 0 {
                cache.answer_over(answer, awaits & ZEXT_AFTER_ANSWER_CUT != 0);
            }
            cache.run_begins(answer);
        }
        // Whoever has either asks for this run again once it is through.
        let Some(mut release) = self.release.try_lock() else {
            return false;
        };
        let pieces = self.is_segmented().then(|| self.segments.try_lock());
        let let_go = match pieces {
            Some(None) => false,
            pieces => {
                let mut pieces = pieces.flatten();
                let let_go = self.send_owed(lane, answer, release.room, pieces.as_deref_mut());
                drop(pieces);
                // With the room held, which a drop of the cache waits for before it lets go of the lanes.
                self.ask_due();
                let_go
            }
        };
        drop(release);
        // Whoever found the room in use meanwhile left what every link is owed to this run.
        self.release_held(false);
        let_go
    }

    /// Put each frame the link of `answer` is owed, from `room`, cut by `pieces` under `segmented`:
    /// whether nothing is left and `lane` was let go of.
    fn send_owed(
        &self,
        lane: &Lane,
        answer: Answer,
        room: &mut [u8],
        mut pieces: Option<&mut Option<SegmentSender>>,
    ) -> bool {
        let to = Owed::Link(answer);
        loop {
            let (next, closes) = {
                let mut cache = locked(&self.cache);
                let Some(cache) = cache.as_mut() else {
                    lane.let_go();
                    return true;
                };
                let closes = cache.is_closing();
                match cache.next_owed(to, room) {
                    Some(next) => (next, closes),
                    None if self.out_of_time.load(Ordering::Acquire) => {
                        return Self::let_go_short(cache, lane, answer);
                    }
                    None => {
                        let done = cache.may_let_go(answer);
                        if done {
                            // Under the lock, so what is recorded from here on goes there by itself.
                            lane.let_go();
                            cache.let_go(answer);
                        }
                        return done;
                    }
                }
            };
            let waited = lane.waits.take();
            if waited.is_some() && !next.again {
                // The frame the link has a part of is gone: a run that puts nothing gives that up. This one
                // stays handed out for the run asked for, ahead of what an answer that begins now is owed.
                let _ = lane.call(&self.publisher);
                return false;
            }
            let frame = room.get(..next.len).unwrap_or_default();
            let put = self.put_by(pieces.as_deref_mut(), frame, waited.flatten(), true, 0);
            let busy = put.as_ref().err();
            if let Some(refused) = busy.filter(|refused| refused.code == ZEXT_ERR_BUSY) {
                // Of a cache that is dropped nothing more is recorded, so the run ends though it makes
                // the put it was refused untried again.
                let again = closes && refused.untried;
                if again || !self.out_of_time.load(Ordering::Acquire) {
                    lane.waits.set(Some(refused.cut));
                    if again {
                        continue;
                    }
                    return false;
                }
                if let Some(cache) = locked(&self.cache).as_mut() {
                    return Self::let_go_short(cache, lane, answer);
                }
                lane.let_go();
                return true;
            }
            if let Some(cache) = locked(&self.cache).as_mut() {
                cache.owed_went(to, &next, put.is_ok());
            }
        }
    }

    /// Let go of `lane` in its run, giving up what the link of `answer` is owed still in `cache`.
    fn let_go_short(cache: &mut ReplayPublisher<'_>, lane: &Lane, answer: Answer) -> bool {
        lane.gives_up()
            .store(cache.owed_to(answer), Ordering::Relaxed);
        lane.let_go();
        cache.link_gone(answer);
        true
    }

    /// Send each link that is passed over what it is owed, the cache being dropped by `thread`, the
    /// calling one, since `from`: by the runs of its node, which wait for no room, asked for until
    /// nothing is owed or [`LAST_SENDS_MS`] passed. The runs that are asked for then give up the rest,
    /// which the session counts as lost on the link. Asking for a run
    /// looks at the links where no other thread reads the session, and reads nothing.
    fn send_to_links(&self, from: Instant, thread: usize) {
        // Inside a send of an answer no other goes on, however long this waits.
        let waits = self.answering.load(Ordering::Acquire) != thread;
        loop {
            let over = !waits || from.elapsed().as_millis() >= LAST_SENDS_MS;
            self.out_of_time.store(over, Ordering::Release);
            let owed = || {
                locked(&self.cache)
                    .as_ref()
                    .map_or(0, |cache| cache.owed_links())
            };
            for answer in each_answer(owed()) {
                if let Some(lane) = self.lanes.get(answer) {
                    // Refused where the link went meanwhile, whose last run says so.
                    let _ = lane.call(&self.publisher);
                }
            }
            // Another thread that is in the run makes the one asked for, but none that waits for this.
            let spent = from.elapsed().as_millis() >= LAST_SENDS_MS + LAST_RUNS_MS;
            if owed() == 0 || !waits || spent {
                return;
            }
            wz_host_sync::sleep_us(1_000);
        }
    }

    /// Let go of the cache, after which nothing of the program's storage is read or written, nor
    /// anything put on its publisher. What a link is owed is sent first, since nothing sends it later,
    /// as far as its link has room, behind an answer or not: to each link once, and no more once puts a
    /// link had no room for took [`LAST_SENDS_MS`] together. The thread that sends it is waited for,
    /// unless it is this one, inside a put of its own, which reads nothing once that put returns. The
    /// thread that sends an answer is waited for the same way. The answers not sent whole are given up
    /// by who has the turn, or takes it once the session has room.
    fn finish(&self) {
        if let Some(cache) = locked(&self.cache).as_mut() {
            cache.close();
        }
        let thread = wz_host_sync::current_thread();
        // Said with the cache locked, so a run of another thread that finds no cache has it too.
        let take = || {
            let mut kept = locked(&self.cache);
            let standing = kept.as_ref().map_or(0, |cache| {
                for answer in each_answer(cache.standing()) {
                    if let Some(lane) = self.lanes.get(answer) {
                        lane.gives_up()
                            .store(cache.owed_to(answer), Ordering::Relaxed);
                    }
                }
                cache.standing()
            });
            kept.0.storage_goes_back();
            standing
        };
        let standing = if self.releasing.load(Ordering::Acquire) == thread {
            take()
        } else {
            let from = Instant::now();
            self.send_held(&mut locked(&self.release), Sends::Last(from), thread);
            self.send_to_links(from, thread);
            let _release = locked(&self.release);
            take()
        };
        if self.answering.load(Ordering::Acquire) != thread {
            drop(locked(&self.turn));
        }
        for answer in each_answer(standing) {
            let Some(lane) = self.lanes.get(answer) else {
                continue;
            };
            // Refused while another thread is in its run, which finds no cache and lets go of it, or is
            // through, having found the cache before it was taken and the room it sends from in use.
            let code = loop {
                match lane.let_go() {
                    ZEXT_ERR_BUSY => wz_host_sync::sleep_us(100),
                    code => break code,
                }
            };
            if code == Z_OK {
                // SAFETY: the share it held while it stood ([`Self::stand`]).
                drop(unsafe { share_of::<Self>(lane.shared.get()) });
            }
        }
        // The queries that wait for a place are told that there is none.
        self.place_came();
    }

    /// Have the lane at the place of `answer` stand for the link `query` came by: the number of the
    /// link, 0 where none does.
    ///
    /// # Safety
    /// `query` is the loaned query the queryable's callback was handed.
    unsafe fn stand(&self, query: *const z_loaned_query_t, answer: Answer) -> u64 {
        let Some(lane) = self.lanes.get(answer) else {
            return 0;
        };
        lane.waits.set(None);
        // Nothing passes the link over before the answer begins.
        lane.passes_from().store(0, Ordering::Relaxed);
        lane.gives_up().store(0, Ordering::Relaxed);
        lane.awaits().store(
            ZEXT_AFTER_ANSWER_OVER | ZEXT_AFTER_ANSWER_PUTS | ZEXT_AFTER_ANSWER_LINK,
            Ordering::Relaxed,
        );
        if self.runs_after(query, lane.node.get().cast()) != Z_OK {
            return 0;
        }
        (*lane.node.get()).link
    }

    /// Have the session run `node`, one of this state's, for `query`, with a share of the state its
    /// run lets go of.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn runs_after(
        &self,
        query: *const z_loaned_query_t,
        node: *mut zext_after_answer_t,
    ) -> ZResult {
        let share = self.share();
        let code = crate::ffi::aside(|| zext_interface_after_answer(query, node));
        if code == Z_OK {
            // The run's, which may have been made and let go of one by now.
            core::mem::forget(share);
        }
        code
    }

    /// Another share of the state.
    fn share(&self) -> Counted<Self> {
        // SAFETY: the node's context is the place of the state (`zext_replay_publisher_new_in`), which
        // nothing writes after; and whoever borrows the state holds a share of it.
        unsafe {
            let state = (*self.after.get()).context.cast::<Self>();
            Counted::another_of(NonNull::new_unchecked(state))
        }
    }

    /// End the answer to `query` as its requester is `told`: once its final has left, so what was held
    /// is on the link behind it and an answer cut meanwhile is counted, or at once where the session
    /// runs nothing after it. An answer given up is marked so before its query is let go of.
    ///
    /// # Safety
    /// As [`Self::runs_after`]'s.
    unsafe fn end(&self, query: *const z_loaned_query_t, told: Told) -> Settled {
        let whole = told.is_whole();
        let node = if whole { &self.after } else { &self.short };
        if self.runs_after(query, node.get()) != Z_OK {
            self.end_answer(query, !whole);
        }
        Settled::ended(told)
    }

    /// Whether the program dropped the cache, after which nothing of its storage is read.
    fn is_gone(&self) -> bool {
        locked(&self.cache).as_ref().is_none()
    }

    /// Send `frame` as the shape says, from `cut` on, each reply by `reply`.
    fn send_frame(
        &self,
        frame: &[u8],
        cut: Option<Cut>,
        reply: &dyn Fn(&[u8]) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        if !self.is_segmented() {
            return reply(frame);
        }
        let chunk = locked(&self.cuts).chunk;
        let mut segments = locked(&self.segments);
        let sender = segments.as_mut().ok_or(Stop::Never)?;
        let split = match cut {
            Some(cut) => sender.split_rest(frame, chunk, cut, reply),
            None => sender.split(frame, chunk, reply),
        };
        match split {
            Ok(_) => Ok(()),
            Err(SplitError::Emit {
                error: Stop::Refused(_),
                transfer,
                sent,
                ..
            }) => Err(Stop::Refused(Some(Cut { transfer, sent }))),
            Err(_) => Err(Stop::Never),
        }
    }

    /// Send `query` what `answer` has left to tell it, from `cut` on, each frame copied into `room`:
    /// what it was told, or, where the session refused a reply, the cut its pieces stopped at.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn send_rest(
        &self,
        room: &mut [u8],
        answer: Answer,
        query: *const z_loaned_query_t,
        mut cut: Option<Cut>,
    ) -> Result<Told, Option<Cut>> {
        let keyexpr = z_query_keyexpr(query);
        let reply = |bytes: &[u8]| {
            let sent = with_payload(bytes, |payload| {
                crate::ffi::aside(|| z_query_reply(query, keyexpr, payload, core::ptr::null()))
            });
            if sent != Z_OK {
                return Err(Stop::Refused(None));
            }
            // A callback the reply ran may have dropped the cache: the storage is read no more.
            if self.is_gone() {
                return Err(Stop::Never);
            }
            Ok(())
        };
        loop {
            let next = match locked(&self.cache).as_ref() {
                Some(cache) => cache.next_frame(answer, room),
                None => Next::Lost,
            };
            let next = match next {
                Next::Frame(next) => next,
                Next::Whole(went) => return Ok(Told::whole(&went)),
                Next::Lost => return Ok(Told::short()),
            };
            let frame = room.get(..next.len).unwrap_or_default();
            match self.send_frame(frame, cut.take(), &reply) {
                Ok(()) => {
                    if let Some(cache) = locked(&self.cache).as_mut() {
                        cache.frame_went(answer, &next);
                    }
                }
                Err(Stop::Refused(cut)) => return Err(cut),
                Err(Stop::Never) => return Ok(Told::short()),
            }
        }
    }

    /// `answer` sends nothing more: its place is the next query's, and `query` is `told` its end
    /// ([`Self::end`]).
    ///
    /// # Safety
    /// As [`Self::runs_after`]'s.
    unsafe fn over(&self, answer: Answer, query: *const z_loaned_query_t, told: Told) -> Settled {
        let has_lane = locked(&self.cache)
            .as_mut()
            .is_some_and(|cache| cache.leave_answer(answer, told.is_whole()));
        if !has_lane {
            return self.end(query, told);
        }
        if !told.is_whole() {
            // Refused where the link is gone, or past what a session waits for: the cache knows.
            let _ = self.runs_after(query, self.gives_up.get());
        }
        Settled::ended(told)
    }

    /// Whether the session tells this once the link `query` came on may have room ([`after_room`]),
    /// however many queries it waits for: not where that link is gone.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn tells_of_room(&self, query: *const z_loaned_query_t) -> bool {
        // Refused as waited for already: another link's room came first, and this one's comes yet.
        matches!(self.runs_after(query, self.room.get()), Z_OK | Z_EINVAL)
    }

    /// Leave `answer`, a reply of which the session refused at `cut`, until its link has room, or
    /// give it up where the session tells of no room: its link is gone.
    ///
    /// # Safety
    /// The caller sends the answers.
    unsafe fn wait_for_room(&self, answer: Answer, query: Kept, cut: Option<Cut>) {
        // Held as the session is asked, so a room told at once finds the row.
        let mut line = locked(&self.line);
        if self.tells_of_room(query.loan()) {
            line.waits(answer, query, within(cut));
            return;
        }
        drop(line);
        let settled = self.over(answer, query.loan(), Told::short());
        query.let_go(settled);
    }

    /// What the cache has for a query that asks to be answered: a place, taken for it.
    fn place(&self) -> AnswerPlace {
        match locked(&self.cache).as_mut() {
            Some(cache) => cache
                .take_place()
                .map_or(AnswerPlace::Taken, AnswerPlace::Free),
            None => AnswerPlace::Gone,
        }
    }

    /// The answer to `query` begins at the place `answer`, of every frame the rings hold now.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn begin(&self, answer: Answer, query: *const z_loaned_query_t) {
        let link = self.stand(query, answer);
        if let Some(cache) = locked(&self.cache).as_mut() {
            let from = cache.begin_answer(answer, link);
            if let Some(lane) = self.lanes.get(answer) {
                // With the cache locked, so that what is owed and what passes over are one decision.
                lane.passes_from().store(from, Ordering::Relaxed);
            }
        }
    }

    /// An answer left its place outside the turn of the thread that sends the answers, or the cache was
    /// dropped: go on with the queries that wait for a place, unless another thread, or this one further
    /// up its stack, sends the answers, which looks for them once more before it is through.
    fn place_came(&self) {
        // Let go of before the answers are gone on with.
        let turn = locked(&self.line).place_came();
        if turn {
            // SAFETY: the turn is this thread's.
            self.with_turn(|room| unsafe { self.go_on(room) });
        }
    }

    /// Go on with the answers the turn is for, each until it is over or its link has no room, and begin
    /// that of every query that waited for a place there is one for, until the turn ends
    /// ([`AnswerLine::next_ready`]).
    ///
    /// # Safety
    /// The caller sends the answers.
    unsafe fn go_on(&self, room: &mut [u8]) {
        loop {
            // The line is let go of before a reply.
            let next = locked(&self.line)
                .next_ready(|| self.place(), |query| self.tells_of_room(query.loan()));
            let (answer, query, at) = match next {
                Some(NextAnswer::GoesOn(answer, query, at)) => (answer, query, at),
                Some(NextAnswer::Begins(answer, query)) => {
                    self.begin(answer, query.loan());
                    locked(&self.line).is_ready(answer, query);
                    continue;
                }
                Some(NextAnswer::Never(query)) => {
                    let settled = self.end(query.loan(), Told::short());
                    query.let_go(settled);
                    continue;
                }
                None => return,
            };
            match self.send_rest(room, answer, query.loan(), cut_of(at)) {
                Ok(told) => {
                    let settled = self.over(answer, query.loan(), told);
                    query.let_go(settled);
                }
                Err(cut) => self.wait_for_room(answer, query, cut),
            }
        }
    }

    /// Run `f` on the room a frame is sent from, as the thread that sends the answers, which the
    /// caller is.
    fn with_turn<R>(&self, f: impl FnOnce(&mut [u8]) -> R) -> R {
        let mut room = locked(&self.turn);
        self.answering
            .store(wz_host_sync::current_thread(), Ordering::Release);
        let done = f(&mut room);
        self.answering.store(0, Ordering::Release);
        drop(room);
        // A run that found the answers' splitter taken left what it had to them. Asked for with the room
        // let go of, which a run that goes on with an answer takes.
        self.ask_due();
        done
    }

    /// Answer `query` with every frame of the rings as they stand, as the shape says: here as far as
    /// its link takes it, and the rest once that has room. One that comes with [`MOST_ANSWERS`] under way
    /// waits until one of them is over, and is answered as one that comes then. One that cannot be kept
    /// so long is answered with an error alone, as is every one of a cache the program dropped.
    ///
    /// # Safety
    /// `query` is the loaned query the queryable's callback was handed.
    unsafe fn answer(&self, query: *const z_loaned_query_t) -> Settled {
        let arrives = locked(&self.line).arrives(|| self.place(), || Kept::settled(query));
        let answer = match arrives {
            Arrives::Begins(answer) => answer,
            Arrives::Waits(settled) => return settled,
            Arrives::Refused => {
                if let Some(cache) = locked(&self.cache).as_mut() {
                    // Of no frame, which the end below ends.
                    cache.begin_no_frame();
                }
                return self.end(query, Told::short());
            }
        };
        self.begin(answer, query);
        let place = locked(&self.line).line_up(answer, || Kept::settled(query));
        match place {
            LinedUp::Turn => {}
            LinedUp::Ready(settled) => return settled,
            LinedUp::Refused => {
                let settled = self.over(answer, query, Told::short());
                self.place_came();
                return settled;
            }
        }
        self.with_turn(|room| {
            let settled = match self.send_rest(room, answer, query, None) {
                Ok(told) => self.over(answer, query, told),
                Err(cut) => match Kept::settled(query) {
                    Some((kept, settled)) => {
                        self.wait_for_room(answer, kept, cut);
                        settled
                    }
                    None => self.over(answer, query, Told::short()),
                },
            };
            self.go_on(room);
            settled
        })
    }
}

/// The queryable's callback: answer the query.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    // The closure's share, which its drop lets go of (`on_query_drop`).
    let shared = ManuallyDrop::new(share_of::<Shared>(context));
    let _ = crate::ffi::catch(|| {
        let _: Settled = shared.answer(query);
    });
}

/// What the session runs once the final of an answer left, or never will: the answer is over, cut or
/// not as the node's `awaits` says, and what was held for it goes out. Run again while a link has no
/// room for that. `context` is a share of the state, let go of by the last run.
unsafe extern "C" fn after_final(context: *mut c_void) {
    after_answer(context, |shared| {
        // SAFETY: the node lies in the state, which the share keeps, and the session writes the word
        // of it as this reads it.
        let awaits = unsafe { AtomicU32::from_ptr(addr_of_mut!((*shared.after.get()).awaits)) };
        awaits.load(Ordering::Relaxed) & ZEXT_AFTER_ANSWER_CUT != 0
    });
}

/// The same behind an answer that was given up.
unsafe extern "C" fn after_short(context: *mut c_void) {
    after_answer(context, |_| true);
}

/// What the session runs in its turn where it runs nothing behind an answer that ended
/// ([`Shared::end_answer`]): what was held goes out. Run again as [`after_final`] is.
unsafe extern "C" fn after_turn(context: *mut c_void) {
    puts_held(context, |shared| shared.release_held(true));
}

/// The run of the share `context` is, of an answer `cut` says was cut or not.
///
/// # Safety
/// [`puts_held`]'s.
unsafe fn after_answer(context: *mut c_void, cut: fn(&Shared) -> bool) {
    puts_held(context, |shared| shared.run_after_final(cut(shared)));
}

/// The run `run` of the share `context` is, which comes again where it says so.
///
/// # Safety
/// `context` is a share of the state, left to this until its last run.
unsafe fn puts_held(context: *mut c_void, run: impl FnOnce(&Shared) -> bool) {
    let shared = ManuallyDrop::new(share_of::<Shared>(context));
    let comes = crate::ffi::catch(|| run(&shared));
    // The share is the next run's where the session makes one.
    if !matches!(comes, Some(true)) {
        drop(ManuallyDrop::into_inner(shared));
    }
}

/// What gives an answer up puts nothing: its lane is told of the end. `context` is a share of the
/// state, let go of here.
unsafe extern "C" fn after_giving_up(context: *mut c_void) {
    drop(share_of::<Shared>(context));
}

/// What the session runs of a [`Lane`], the `context`: once its answer is over, once its link has room
/// again, whenever the cache asks, and a last time as the link goes. The share of the state is let go
/// of with the lane.
unsafe extern "C" fn after_link(context: *mut c_void) {
    let lane = &*context.cast_const().cast::<Lane>();
    let shared = ManuallyDrop::new(share_of::<Shared>(lane.shared.get()));
    let let_go = crate::ffi::catch(|| {
        let place = shared.lanes.place_of(lane);
        let let_go = place.is_some_and(|answer| shared.run_lane(lane, answer));
        if let_go {
            shared.place_came();
        }
        let_go
    });
    if matches!(let_go, Some(true)) {
        drop(ManuallyDrop::into_inner(shared));
    }
}

/// What the session runs once a link has room to go on with its answer: every answer that waits is
/// tried again, as the session does not say whose link it is. `context` is a share of the state, let
/// go of here.
unsafe extern "C" fn after_room(context: *mut c_void) {
    let shared = share_of::<Shared>(context);
    let _ = crate::ffi::catch(|| {
        let turn = locked(&shared.line).room_came();
        if turn {
            shared.with_turn(|room| shared.go_on(room));
        }
    });
}

/// A node of the state for the session to run `run` by, once what it `awaits` has come.
fn awaiting(run: unsafe extern "C" fn(*mut c_void), awaits: u32) -> zext_after_answer_t {
    zext_after_answer_t {
        run: Some(run),
        context: core::ptr::null_mut(),
        next: core::ptr::null_mut(),
        waits: 0,
        awaits,
    }
}

/// The queryable's drop: release its share of the state.
unsafe extern "C" fn on_query_drop(context: *mut c_void) {
    drop(share_of::<Shared>(context));
}

/// How many bytes of storage a cache of `shape` takes, written to `out`, which is 0 on every
/// error.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `shape` or `out`; `Z_EINVAL` for a `struct_size`
/// short of the shape, or a shape with no depth, no instance or no frame room;
/// `ZEXT_ERR_UNSUPPORTED` for a longer shape with a member this build does not have;
/// `ZEXT_ERR_SYSTEM_OUT_OF_MEMORY` for a size past what an object may take.
///
/// # Safety
/// `shape` is null or valid; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_storage_size(
    shape: *const zext_replay_shape_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let size = crate::sized_in::read_in(shape).and_then(|shape| {
            let shape = shape_of(&shape);
            if shape.depth == 0 || shape.instances == 0 || shape.frame_max == 0 {
                return Err(Z_EINVAL);
            }
            Ok(storage_bytes_of(&shape))
        });
        size_into(out, size)
    })
}

/// A replay cache of `shape` in the `len` bytes at `storage`, made on `session` (whose policies and
/// `REPLAY_DEPTH_MAX` it reads, once) and putting the message on `publisher`. It records and
/// answers nothing until the program records a frame and serves.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// reason on `_Z_ERR_CONFIG_INVALID_VALUE` and the gravestone otherwise.
///
/// Returns `Z_ERR_NULL` for a null `this_`, session, publisher, shape or storage;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `_Z_ERR_CONFIG_INVALID_VALUE` for a shape out of
/// range (a depth past the session's `REPLAY_DEPTH_MAX` among them); `Z_EINVAL` for a `len` short of
/// what `zext_replay_publisher_storage_size` answers; `ZEXT_ERR_UNSUPPORTED` for a session whose
/// replay policy has a value this door does not know (a core of a later extension interface);
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the cache; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `session` and `publisher` are null or loans of this library, kept until
/// the cache is dropped; `storage` is null or writable for `len` bytes, left to the cache until it
/// is dropped; `shape` is null or valid; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_new_in(
    this_: *mut zext_owned_replay_publisher_t,
    storage: *mut c_void,
    len: usize,
    session: *const z_loaned_session_t,
    publisher: *const z_loaned_publisher_t,
    shape: *const zext_replay_shape_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_replay_publisher_t::null_value();
        if publisher.is_null() || shape.is_null() {
            return Z_ERR_NULL;
        }
        let Some(mut storage) = Lent::new(storage, len) else {
            return Z_ERR_NULL;
        };
        let facts = match replay_facts(session) {
            Ok(facts) => facts,
            Err(code) => return code,
        };
        let policy = facts.policy;
        let shape = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape_of(&shape),
            Err(code) => return code,
        };
        let depth_max = quota_of_count(facts.depth_max);
        // The cache's part, and the rooms of two frames behind it.
        let mut parts = || {
            let links = beside_of(&shape)?.links;
            let total = storage_bytes_of(&shape).filter(|&total| total <= len)?;
            let rooms = shape.frame_max.checked_mul(2)?;
            let cache = storage.split(total.checked_sub(rooms)?)?;
            let answer = storage.split(shape.frame_max)?;
            let release = storage.split(shape.frame_max)?;
            Some((
                links,
                [cache, answer, release].map(|part| part.into_bytes()),
            ))
        };
        let made = match parts() {
            Some((links, [cache, answer, release])) => {
                ReplayPublisher::admit(cache, shape, depth_max, policy.serve_holds_sends)
                    .map(|cache| (links, cache, answer, release))
            }
            // Storage short of what the shape takes, or a shape whose size overflows: what the cache
            // says over no storage, which names a fault of the shape first and writes nothing.
            None => ReplayPublisher::admit(&mut [], shape, depth_max, policy.serve_holds_sends)
                .and(Err(CreateRefused::StorageShort)),
        };
        let (links, cache, answer, release) = match made {
            Ok(made) => made,
            Err(why) => {
                let Some(text) = create_text(why) else {
                    let need = storage_bytes_of(&shape).unwrap_or(usize::MAX);
                    return crate::ffi::short_storage(need, len);
                };
                tell_refusal(refusal, text);
                return Z_ERR_CONFIG_INVALID_VALUE;
            }
        };
        let Ok(lanes) = Lanes::new(links, Lane::new) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        let Some(mut room) = Counted::<Shared>::try_room() else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        write_fields!(room.place().as_mut_ptr(), Shared {
            segments: ThreadsMutex::for_threads(None),
            live_segments: ThreadsMutex::for_threads(None),
            cuts: ThreadsMutex::for_threads(Cuts::default()),
            shape: policy.reply_shape,
            turn: ThreadsMutex::for_threads(answer),
            answering: AtomicUsize::new(0),
            release: ThreadsMutex::for_threads(Release {
                room: release,
                waits: None,
                untried: false,
            }),
            releasing: AtomicUsize::new(0),
            comes_again: AtomicBool::new(false),
            out_of_time: AtomicBool::new(false),
            lanes: lanes,
            // The loan's words, copied as a C program copies the struct its header declares.
            publisher: core::ptr::read(publisher),
            after: UnsafeCell::new(awaiting(
                after_final,
                ZEXT_AFTER_ANSWER_OVER | ZEXT_AFTER_ANSWER_PUTS,
            )),
            short: UnsafeCell::new(awaiting(
                after_short,
                ZEXT_AFTER_ANSWER_OVER_SHORT | ZEXT_AFTER_ANSWER_PUTS,
            )),
            held: UnsafeCell::new(awaiting(
                after_turn,
                ZEXT_AFTER_ANSWER_ROOM | ZEXT_AFTER_ANSWER_PUTS,
            )),
            gives_up: UnsafeCell::new(awaiting(after_giving_up, ZEXT_AFTER_ANSWER_OVER_SHORT)),
            room: UnsafeCell::new(awaiting(after_room, ZEXT_AFTER_ANSWER_ROOM)),
        } in_place {
            cache => |at| Cached::write_locked(at, cache),
            line => |at: *mut ThreadsMutex<AnswerLine<Kept>>| {
                let line = ThreadsMutex::init_lock_at(NonNull::new_unchecked(at));
                AnswerLine::<Kept>::write_at(&mut *line.as_ptr().cast());
            },
        });
        // SAFETY: written whole just above.
        let shared = room.filled();
        let state = Counted::as_ptr(&shared).as_ptr();
        let context = state.cast::<c_void>();
        for node in [
            &shared.after,
            &shared.short,
            &shared.held,
            &shared.gives_up,
            &shared.room,
        ] {
            (*node.get()).context = context;
        }
        for lane in shared.lanes.iter() {
            lane.shared.set(context);
            let node = lane.node.get();
            (*node).after.context = core::ptr::from_ref(lane).cast_mut().cast();
            (*node).publisher = addr_of!((*state).publisher);
        }
        let handle = heap_box(|| Handle {
            shared,
            session: core::ptr::read(session),
            queryable: ThreadsMutex::for_threads(None),
        });
        match handle {
            Ok(handle) => {
                (*this_).handle = Box::into_raw(handle).cast::<c_void>();
                Z_OK
            }
            Err(_) => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    })
}

/// Record `frame`, sent at `time_ms` (the program's clock, which orders an answer) on instance
/// `instance`, without sending it: the answers that begin from here on have it, and no link is owed it.
/// What the program puts on the cache's publisher by itself goes to every link, answered or not.
///
/// Returns `Z_OK`; `Z_EINVAL` for an instance the cache does not have or a frame longer than its
/// `frame_max` (nothing recorded); `Z_ERR_NULL` for a null cache, the gravestone, or a null frame
/// with a length.
///
/// # Safety
/// `this_` is null or a loaned cache; `frame` is readable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_record(
    this_: *const zext_loaned_replay_publisher_t,
    instance: usize,
    time_ms: u64,
    frame: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        if frame.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let recorded = match locked(&handle.shared.cache).as_mut() {
            Some(cache) => cache.record(instance, time_ms, bytes_arg(frame, len)),
            None => return Z_ERR_NULL,
        };
        if let Err(why) = recorded {
            return record_code(why);
        }
        Z_OK
    })
}

/// Record `frame`, sent at `time_ms` on instance `instance`, and put it on the cache's publisher. A
/// link whose query is answered is passed over, so the call waits for none of its room, and has the
/// frame from the cache at its own pace: under `replay-serve-holds-sends = on` behind the final of its
/// last answer, a `ZEXT_REPLAY_SEND_EVENT` frame each and of the `ZEXT_REPLAY_SEND_PERIODIC` ones the
/// latest of its instance, and else as soon as it has room. `dispatch` may be null; it receives
/// `ZEXT_REPLAY_SENT`, or, while such a link is behind under `on`, a `ZEXT_REPLAY_HELD`,
/// `_HELD_REPLACED`, `_DEFERRED` or `_DEFERRED_OVERWROTE` value.
///
/// Where the links of the queries cannot be told apart the frame is held for every link under `on`,
/// and goes out once the final of the last answer has left, the final of a query past the 32 a session
/// waits for at once not waited for.
///
/// Under `replay-reply-shape = segmented` the frame goes out as the pieces of the segment profile
/// the serve door was given, numbered apart from the answers' transfers, so a subscriber joins the
/// live frames as it joins the replies; such a cache puts nothing before it serves.
///
/// The frame is recorded before it is put, whether or not the put succeeds. Returns `Z_OK` when it
/// was put or held; the put's code when the put (of a piece) failed, or when a peer missed one that
/// another took, every piece having been put (`crate::piece_put`); `Z_EINVAL` for an instance
/// the cache does not have, a frame longer than its `frame_max`, a kind this library does not know,
/// or under `segmented` a cache that does not serve yet (nothing recorded), and under `segmented`
/// a frame the segment sender refuses (recorded, not put); `Z_ERR_NULL` for a null cache, the
/// gravestone, or a null frame with a length.
///
/// # Safety
/// `this_` is null or a loaned cache; `frame` is readable for `len` bytes; `dispatch` is null or
/// writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_put(
    this_: *const zext_loaned_replay_publisher_t,
    instance: usize,
    time_ms: u64,
    frame: *const u8,
    len: usize,
    kind: zext_replay_kind_t,
    dispatch: *mut zext_replay_dispatch_t,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        if frame.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let kind = match kind {
            ZEXT_REPLAY_SEND_PERIODIC => SendKind::Periodic,
            ZEXT_REPLAY_SEND_EVENT => SendKind::Event,
            _ => return Z_EINVAL,
        };
        // A callback of the put may drop the cache.
        let shared = handle.shared.clone();
        if !shared.can_send() {
            return Z_EINVAL;
        }
        let frame = bytes_arg(frame, len);
        // To how many links a frame held for every link would go is the session's to say, which is asked
        // with the cache let go of, and again where an answer began meanwhile.
        let mut asked: Option<(u32, u32)> = None;
        let sent = loop {
            let as_of = match locked(&shared.cache).as_mut() {
                Some(cache) => {
                    let as_of = cache.numbered();
                    if !cache.holds_for_all() || asked.is_some_and(|(of, _)| of == as_of) {
                        let links = asked.map_or(0, |(_, links)| links);
                        break cache.send(instance, time_ms, frame, kind, |_| links);
                    }
                    as_of
                }
                None => return Z_ERR_NULL,
            };
            asked = Some((as_of, shared.reaches(as_of)));
        };
        let sent = match sent {
            Ok(sent) => sent,
            Err(why) => return record_code(why),
        };
        if !dispatch.is_null() {
            *dispatch = dispatch_code(sent.told);
        }
        if !sent.goes {
            return Z_OK;
        }
        let put = shared.put(frame, None, false, sent.as_of);
        if let Some(cache) = locked(&shared.cache).as_mut() {
            cache.send_went(&sent);
        }
        shared.ask_due();
        match put {
            Ok(code) => code,
            Err(refused) => refused.code,
        }
    })
}

/// The defaults [`zext_replay_serve_options_default`] writes.
const SERVE_DEFAULTS: Defaults = defaults!(sized zext_replay_serve_options_t);

/// Fill in the default serve options: no segment profile, chunks of 0 bytes.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_replay_serve_options_default(
    this_: *mut zext_replay_serve_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), SERVE_DEFAULTS) };
}

/// Serve the cache: declare, on the cache's session, a queryable on `keyexpr` followed by
/// `suffix` (the program's data, NUL-terminated, appended as it is), which answers each query with
/// the rings' frames in ascending (time, instance, sequence) order, then the final. Under
/// `replay-reply-shape = segmented`, `options` names the segment profile each frame is answered as
/// the pieces of; under `frame-per-sample` it may be null, and one given is judged and not used.
///
/// `refusal` may be null; when it is not, it holds the gravestone on success and the reason on
/// `_Z_ERR_CONFIG_INVALID_VALUE`. Returns `Z_ERR_NULL` for a null cache, keyexpr or suffix, the
/// gravestone, or under `segmented` null options, profile or values; `ZEXT_ERR_UNSUPPORTED` for a
/// reserved byte of `options` set, or a byte past this build's struct; `Z_EINVAL` for options whose
/// `struct_size` is short of the base, a suffix or
/// text that is not UTF-8, a cache that serves already, or a chunk size of 0 under `segmented`;
/// `Z_EINVAL` for a suffixed key that is not a key expression; `_Z_ERR_CONFIG_INVALID_VALUE`
/// for a segment profile or values refused; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room
/// for the key or a profile; otherwise what `z_declare_queryable` answers.
///
/// # Safety
/// `this_` is null or a loaned cache; `keyexpr` is null or a loaned keyexpr; `suffix` is null or a
/// NUL-terminated C string; `options` is null or valid, its texts null or NUL-terminated;
/// `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_serve(
    this_: *const zext_loaned_replay_publisher_t,
    keyexpr: *const z_loaned_keyexpr_t,
    suffix: *const c_char,
    options: *const zext_replay_serve_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        if keyexpr.is_null() || suffix.is_null() {
            return Z_ERR_NULL;
        }
        let (Some(key), Some(suffix)) = (keyexpr_text(keyexpr), utf8_arg(suffix)) else {
            return Z_EINVAL;
        };
        let Ok(served) = try_sentence![key, suffix] else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        // The key is made here, of the caller's key and suffix: a text no view holds is refused
        // before anything else is read.
        let mut view: z_view_keyexpr_t = core::mem::zeroed();
        let made = crate::ffi::step(|| {
            z_view_keyexpr_from_substr(&mut view, served.as_ptr().cast::<c_char>(), served.len())
        });
        if made != Z_OK {
            return made;
        }
        let mut queryable = locked(&handle.queryable);
        if queryable.is_some() {
            return Z_EINVAL;
        }
        let shared = &handle.shared;
        // Judged under a shape that reads none of them too: the program expects what it set to act.
        let options = if options.is_null() && !shared.is_segmented() {
            None
        } else {
            match crate::sized_in::read_in(options) {
                Ok(options) => Some(options),
                Err(code) => return code,
            }
        };
        if let Some(options) = options.filter(|_| shared.is_segmented()) {
            if options.segment_profile.is_null() || options.segment_values.is_null() {
                return Z_ERR_NULL;
            }
            if options.chunk_bytes == 0 {
                return Z_EINVAL;
            }
            let (Some(profile), Some(values)) = (
                utf8_arg(options.segment_profile),
                utf8_arg(options.segment_values),
            ) else {
                return Z_EINVAL;
            };
            let make =
                || SegmentSender::new(profile, values, options.first_transfer, Rollover::Restart);
            match (make(), make()) {
                (Ok(answers), Ok(live)) => {
                    *locked(&shared.cuts) = Cuts {
                        chunk: options.chunk_bytes,
                        next: options.first_transfer,
                    };
                    *locked(&shared.segments) = Some(answers);
                    *locked(&shared.live_segments) = Some(live);
                }
                (Err(why), _) | (_, Err(why)) => {
                    return refuse_document(refusal, "", &why, why.is_no_room());
                }
            }
        }
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        // The closure door refuses only a null closure.
        z_closure_query(
            &mut closure,
            Some(on_query),
            Some(on_query_drop),
            share_out(shared.clone()),
        );
        let mut declared: z_owned_queryable_t = core::mem::zeroed();
        // The closure is consumed on every path: a refusal runs its drop, which lets go of the
        // share handed to it above.
        // A history cache's queryable: a row the session's open kept for caches where it kept any.
        let code = crate::ffi::step(|| {
            zext_interface_declare_history_queryable(
                &handle.session,
                &mut declared,
                z_view_keyexpr_loan(&view),
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            )
        });
        if code == Z_OK {
            *queryable = Some(declared);
        } else {
            // Given before the declaration, whose callback may run at once: a cache that does not
            // serve puts nothing ([`Shared::can_send`]).
            *locked(&shared.live_segments) = None;
        }
        code
    })
}

/// Where the cache stands, written to `out`: `ZEXT_REPLAY_SERVING_IDLE`, `_ANSWERING` or
/// `_RELEASING`. `Z_ERR_NULL` for a null cache, the gravestone or a null `out`; `out` is 0 on an
/// error.
///
/// # Safety
/// `this_` is null or a loaned cache; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_get_phase(
    this_: *const zext_loaned_replay_publisher_t,
    out: *mut zext_replay_serving_phase_t,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = 0;
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        match locked(&handle.shared.cache).as_ref() {
            Some(cache) => {
                *out = phase_code(cache.phase());
                Z_OK
            }
            None => Z_ERR_NULL,
        }
    })
}

/// What the cache counted, written to `out`. `Z_ERR_NULL` for a null cache, the gravestone or a
/// null `out`; `Z_EINVAL` for a `struct_size` short of the base, nothing written then.
///
/// # Safety
/// `this_` is null or a loaned cache; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_get_counts(
    this_: *const zext_loaned_replay_publisher_t,
    out: *mut zext_replay_publisher_counts_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        let counts = match locked(&handle.shared.cache).as_ref() {
            Some(cache) => cache.counts(),
            None => return Z_ERR_NULL,
        };
        out.put(&zext_replay_publisher_counts_t {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: 0,
            recorded: counts.recorded,
            deferred_overwritten: counts.deferred_overwritten,
            periodic_replaced: counts.periodic_replaced,
            answers: counts.answers,
            answers_short: counts.answers_short,
        });
        Z_OK
    })
}

/// Borrow a cache. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned cache.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_loan(
    this_: *const zext_owned_replay_publisher_t,
) -> *const zext_loaned_replay_publisher_t {
    this_.cast::<zext_loaned_replay_publisher_t>()
}

/// The moved form of a cache, for `zext_replay_publisher_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned cache.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_move(
    this_: *mut zext_owned_replay_publisher_t,
) -> *mut zext_moved_replay_publisher_t {
    this_.cast::<zext_moved_replay_publisher_t>()
}

/// Stop serving, release the cache and leave the gravestone: the queryable is undeclared, and the
/// storage is the program's again once this returns (a query still being answered reads nothing
/// of it after). A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved cache.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_drop(this_: *mut zext_moved_replay_publisher_t) {
    crate::abi::owned_row!(drop zext_owned_replay_publisher_t, zext_replay_publisher_drop);
    let Some(held) = this_.cast::<zext_owned_replay_publisher_t>().as_mut() else {
        return;
    };
    // Taken first: what is sent here may call a subscriber of this session's own, and a drop or a put on
    // the cache from there finds the gravestone.
    let mut taken = core::mem::replace(held, zext_owned_replay_publisher_t::null_value());
    crate::abi::obj_drop(
        core::ptr::from_mut(&mut taken).cast(),
        <zext_owned_replay_publisher_t>::facts(),
    );
}

/// Let go of the cache a live handle holds: its queryable is undeclared, what it held is sent, and
/// an answer still in progress finds no cache.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_replay_publisher(handle: *mut c_void) {
    let handle = Box::from_raw(handle.cast::<Handle>());
    if let Some(mut queryable) = locked(&handle.queryable).take() {
        crate::ffi::aside(|| z_undeclare_queryable(z_queryable_move(&mut queryable)));
    }
    // An answer still in progress holds its own share of the state: it finds no cache from
    // here, and the program's storage is no longer referenced.
    handle.shared.finish();
}

crate::abi::impl_type_facts!(
    zext_owned_replay_publisher_t,
    Some(free_replay_publisher as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_replay_publisher_null(
    this_: *mut zext_owned_replay_publisher_t,
) {
    crate::abi::owned_row!(null zext_owned_replay_publisher_t, zext_internal_replay_publisher_null);
    if !this_.is_null() {
        *this_ = zext_owned_replay_publisher_t::null_value();
    }
}

/// Whether the slot holds a cache.
///
/// # Safety
/// `this_` is null or an owned cache.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_replay_publisher_check(
    this_: *const zext_owned_replay_publisher_t,
) -> bool {
    crate::abi::owned_row!(
        check zext_owned_replay_publisher_t,
        zext_internal_replay_publisher_check,
    );
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

// The answers of the library's caches to peers that stop reading. The first line alone is read of a library
// built apart, which has no feature of the name `advanced`.
#[cfg(all(test, not(wz_additional_library)))]
#[cfg(all(
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "config-policy",
    feature = "connectivity",
    feature = "time-base",
    feature = "advanced"
))]
#[path = "replay_publisher/answer_world.rs"]
mod answer_world;

#[cfg(test)]
mod tests {

    /// The options are sized by the program: the default door writes no further than the program's
    /// `struct_size` and keeps it, and the doors' reading takes this build's struct, a struct of the
    /// base in a buffer exactly that long and a longer one with its tail zero, and refuses one
    /// short of the base, and a longer one with a byte set past this build's. Turned red by a
    /// default that writes the whole struct whatever its size, or a door that reads it whole.
    #[test]
    fn the_options_are_read_and_defaulted_no_further_than_their_size() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            SERVE_DEFAULTS,
            &zext_replay_serve_options_t::default(),
            |a, b| {
                (
                    a.struct_size,
                    a.segment_profile,
                    a.segment_values,
                    a.first_transfer,
                    a.chunk_bytes,
                ) == (
                    b.struct_size,
                    b.segment_profile,
                    b.segment_values,
                    b.first_transfer,
                    b.chunk_bytes,
                )
            },
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_replay_serve_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds::<zext_replay_serve_options_t>(
            &zext_replay_serve_options_t::default(),
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes.
                unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
            },
        );
    }

    /// A shape is read no further than its `struct_size`: the size of the storage it takes is
    /// answered for this build's struct, one of the base in a buffer exactly that long and a longer
    /// one with its tail zero, and refused with 0 written for one short of the base or with a byte
    /// set past this build's. Turned red by a door that reads the shape whole.
    #[test]
    fn a_shape_is_read_no_further_than_its_size() {
        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: 64,
            depth: 2,
            instances: 3,
        };
        let mut size = 0usize;
        // SAFETY: a live shape and a local out.
        assert_eq!(
            unsafe { zext_replay_publisher_storage_size(&shape, &mut size) },
            Z_OK
        );
        assert!(size > 0);
        crate::sized_in::the_size_rule_holds(&shape, Z_OK, |at| {
            let mut answered = usize::MAX;
            // SAFETY: the rule's buffers hold their `struct_size` bytes; a local out.
            let code = unsafe { zext_replay_publisher_storage_size(at, &mut answered) };
            assert_eq!(answered, if code == Z_OK { size } else { 0 });
            code
        });
    }
    use super::*;
    use wz_session_core::limit_binding::Quota;

    /// The counts are refused, untouched, to a struct a byte short of theirs, before the cache is
    /// read. Turned red by a write before the size is read.
    #[test]
    fn counts_short_of_their_struct_are_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_replay_publisher_counts_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no cache is named.
                unsafe { zext_replay_publisher_get_counts(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
    }

    /// Where a frame's pieces stopped is kept in a row and read back, and a frame none of whose pieces
    /// went begins anew. Turned red by a cut read back as another, or a frame begun anew behind a
    /// piece of it.
    #[test]
    fn where_a_frames_pieces_stopped_is_read_back_from_its_row() {
        let cut = Cut {
            transfer: u64::MAX,
            sent: 3,
        };
        assert_eq!(cut_of(within(Some(cut))), Some(cut));
        assert_eq!(cut_of(within(None)), None);
    }

    /// An answer is told whole on the cache's word that every frame of it went, and one given up is
    /// not. Turned red by an answer given up told whole.
    #[test]
    fn an_answer_is_whole_once_every_frame_went() {
        let shape = Shape {
            depth: 1,
            instances: 1,
            frame_max: 4,
        };
        let mut storage = alloc::vec![0u8; shape.storage_bytes().expect("a shape that fits")];
        let mut cache = ReplayPublisher::new(&mut storage, shape, Quota::at_most(1), false)
            .expect("a cache over its rings");
        let answer = cache.take_place().expect("a place");
        cache.begin_answer(answer, 0);
        let Next::Whole(went) = cache.next_frame(answer, &mut [0; 4]) else {
            panic!("an empty cache answers no frame");
        };
        assert!(Told::whole(&went).is_whole());
        assert!(!Told::short().is_whole());
    }

    #[test]
    fn every_dispatch_has_a_code_of_its_own() {
        let codes = [
            dispatch_code(Dispatch::Now),
            dispatch_code(Dispatch::Held { replaced: false }),
            dispatch_code(Dispatch::Held { replaced: true }),
            dispatch_code(Dispatch::Deferred { overwrote: false }),
            dispatch_code(Dispatch::Deferred { overwrote: true }),
        ];
        assert_eq!(
            codes,
            [
                ZEXT_REPLAY_SENT,
                ZEXT_REPLAY_HELD,
                ZEXT_REPLAY_HELD_REPLACED,
                ZEXT_REPLAY_DEFERRED,
                ZEXT_REPLAY_DEFERRED_OVERWROTE
            ]
        );
    }

    /// A cache of a session of the simulated world, whose peer hears what it puts and asks it.
    #[cfg(all(
        feature = "app-transport",
        feature = "peer",
        feature = "session-step",
        feature = "config-drive",
        feature = "config-policy",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod in_a_world {
        use super::*;
        use crate::e2e::door_world::{Node, World};
        use crate::ext_interface::zext_interface_bytes_view;
        use crate::get::z_query_consolidation_none;
        use crate::pubsub::{
            z_closure_sample, z_closure_sample_move, z_declare_publisher, z_declare_subscriber,
            z_loaned_sample_t, z_owned_closure_sample_t, z_owned_publisher_t, z_owned_subscriber_t,
            z_publisher_drop, z_publisher_loan, z_publisher_move, z_put, z_put_options_default,
            z_put_options_t, z_sample_payload, z_subscriber_drop, z_subscriber_move,
        };
        use crate::query::{z_declare_queryable, z_queryable_drop};
        use crate::{
            z_closure_reply, z_closure_reply_move, z_get, z_get_options_default, z_get_options_t,
            z_loaned_reply_t, z_owned_closure_reply_t, z_reply_is_ok, z_session_loan,
            z_view_keyexpr_from_str,
        };
        use alloc::sync::Arc;
        use alloc::vec::Vec;

        /// The header's `Z_CONGESTION_CONTROL_BLOCK`.
        const CONGESTION_CONTROL_BLOCK: crate::qos::z_congestion_control_t = 1;
        const KEY: &CStr = c"demo/replay/one";
        const ASKED: &CStr = c"demo/replay/one/ask";

        /// What a get was handed: its replies, its errors, and as the how-manieth get it ended.
        #[derive(Default)]
        struct Get {
            replies: AtomicUsize,
            errors: AtomicUsize,
            ended: AtomicUsize,
            /// How many gets of the same world ended so far.
            all: Arc<AtomicUsize>,
        }

        impl Get {
            fn told(&self) -> [usize; 3] {
                [&self.replies, &self.errors, &self.ended].map(|of| of.load(Ordering::Relaxed))
            }
        }

        unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
            let get = &*context.cast_const().cast::<Get>();
            let count = if z_reply_is_ok(reply) {
                &get.replies
            } else {
                &get.errors
            };
            count.fetch_add(1, Ordering::Relaxed);
        }

        unsafe extern "C" fn on_done(context: *mut c_void) {
            let get = Arc::from_raw(context.cast_const().cast::<Get>());
            let ended = get.all.fetch_add(1, Ordering::Relaxed) + 1;
            get.ended.store(ended, Ordering::Relaxed);
        }

        unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
            let (mut data, mut len) = (core::ptr::null(), 0);
            let read = zext_interface_bytes_view(z_sample_payload(sample), &mut data, &mut len);
            let bytes = if read == Z_OK {
                bytes_arg(data, len)
            } else {
                &[]
            };
            let heard = &*context.cast_const().cast::<Heard>();
            heard
                .lock()
                .expect("no test failed in it")
                .push(bytes.to_vec());
        }

        unsafe fn view(text: &CStr) -> z_view_keyexpr_t {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
            key
        }

        struct Served {
            world: Arc<World>,
            peer: Node,
            session: Node,
            subscriber: z_owned_subscriber_t,
            publisher: z_owned_publisher_t,
            cache: zext_owned_replay_publisher_t,
            _storage: Vec<u8>,
            /// The samples the peer heard.
            heard: Box<Heard>,
            /// The gets that ended, which no other test's count in.
            ended: Arc<AtomicUsize>,
        }

        /// The payloads a peer heard, in the order they came.
        type Heard = std::sync::Mutex<Vec<Vec<u8>>>;

        /// A segment profile of a mark and four two-byte fields, synthetic, and the bytes they take
        /// before a chunk.
        const SEGMENTS: &CStr = c"{\"name\":\"in-a-world\",\"segments\":{\"fields\":[
            {\"name\":\"mark\",\"bytes\":1,\"equals\":\"0x7E\"},
            {\"name\":\"source\",\"bytes\":2},{\"name\":\"seq\",\"bytes\":2},
            {\"name\":\"whole\",\"bytes\":2},{\"name\":\"pos\",\"bytes\":2}],
            \"stream\":[\"source\"],\"transfer\":\"seq\",\"total\":\"whole\",\"offset\":\"pos\",
            \"total_max\":1024}}";
        const PIECE_HEADER: usize = 9;

        /// Three pieces a frame of eight bytes, so a count of sixteen puts ends inside one.
        fn pieces() -> zext_replay_serve_options_t {
            zext_replay_serve_options_t {
                segment_profile: SEGMENTS.as_ptr(),
                segment_values: c"{\"source\":9}".as_ptr(),
                first_transfer: 1,
                chunk_bytes: 3,
                ..zext_replay_serve_options_t::default()
            }
        }

        impl Served {
            /// A cache of the last two frames, one recorded, which holds its puts for an answer.
            unsafe fn new() -> Self {
                Self::shaped(ReplayReplyShape::FramePerSample, 2, 1)
            }

            /// The same of the last `depth` frames of each of `instances`, which sends as `reply` says.
            unsafe fn shaped(reply: ReplayReplyShape, depth: u32, instances: u32) -> Self {
                let world = World::new();
                let peer = world.listening();
                Self::holds_sends(&world, reply);
                let session = world.dialling();
                Self::over(world, session, peer, reply, depth, instances)
            }

            /// Have the next session the world opens hold the puts of its caches for an answer, which they
            /// send as `reply` says.
            fn holds_sends(world: &World, reply: ReplayReplyShape) {
                let segmented = reply == ReplayReplyShape::Segmented;
                world.configure_next_open(move |config| {
                    let shape = if segmented {
                        c"segmented"
                    } else {
                        c"frame-per-sample"
                    };
                    for (policy, value) in [
                        (c"replay-serve-holds-sends", c"on"),
                        (c"replay-reply-shape", shape),
                    ] {
                        // SAFETY: the config the open is about to consume, loaned, and two C strings.
                        let stated = unsafe {
                            crate::config_policy::zext_config_set_policy(
                                config,
                                policy.as_ptr(),
                                value.as_ptr(),
                            )
                        };
                        assert_eq!(stated, Z_OK, "a test build's domain holds it");
                    }
                });
            }

            /// [`Self::shaped`], on `session` of `world`, heard by `peer`.
            unsafe fn over(
                world: Arc<World>,
                session: Node,
                peer: Node,
                reply: ReplayReplyShape,
                depth: u32,
                instances: u32,
            ) -> Self {
                let segmented = reply == ReplayReplyShape::Segmented;
                let heard = Box::<Heard>::default();
                let key = view(KEY);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                let context = core::ptr::from_ref(&*heard).cast_mut().cast();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(on_sample), None, context),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(peer.place()),
                        &mut subscriber,
                        z_view_keyexpr_loan(&key),
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                let loan = z_session_loan(session.place());
                let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(
                        loan,
                        &mut publisher,
                        z_view_keyexpr_loan(&key),
                        core::ptr::null()
                    ),
                    Z_OK
                );
                let shape = zext_replay_shape_t {
                    struct_size: size_of::<zext_replay_shape_t>(),
                    frame_max: 8,
                    depth,
                    instances,
                };
                let mut size = 0;
                assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
                let mut storage = alloc::vec![0u8; size];
                let mut cache = zext_owned_replay_publisher_t::null_value();
                assert_eq!(
                    zext_replay_publisher_new_in(
                        &mut cache,
                        storage.as_mut_ptr().cast(),
                        storage.len(),
                        loan,
                        z_publisher_loan(&publisher),
                        &shape,
                        core::ptr::null_mut()
                    ),
                    Z_OK
                );
                let this = Self {
                    world,
                    peer,
                    session,
                    subscriber,
                    publisher,
                    cache,
                    _storage: storage,
                    heard,
                    ended: Arc::default(),
                };
                this.record();
                let pieces = pieces();
                let options = if segmented {
                    core::ptr::from_ref(&pieces)
                } else {
                    core::ptr::null()
                };
                assert_eq!(
                    zext_replay_publisher_serve(
                        this.loan(),
                        z_view_keyexpr_loan(&key),
                        c"/ask".as_ptr(),
                        options,
                        core::ptr::null_mut(),
                    ),
                    Z_OK
                );
                this.world.turns_to_rest();
                this
            }

            unsafe fn loan(&self) -> *const zext_loaned_replay_publisher_t {
                zext_replay_publisher_loan(&self.cache)
            }

            unsafe fn record(&self) {
                let frame = b"frame";
                let recorded = zext_replay_publisher_record(
                    self.loan(),
                    0,
                    self.world.now_ms(),
                    frame.as_ptr(),
                    frame.len(),
                );
                assert_eq!(recorded, Z_OK);
            }

            unsafe fn shared(&self) -> Counted<Shared> {
                handle_of(self.loan()).expect("a cache").shared.clone()
            }

            /// Ask the cache from the peer, and turn the world until it rests.
            unsafe fn ask(&self) -> Arc<Get> {
                let get = self.asks(ASKED);
                self.world.turns_to_rest();
                get
            }

            /// Ask `key` from the peer, the world not turned.
            unsafe fn asks(&self, key: &CStr) -> Arc<Get> {
                self.asks_from(&self.peer, key)
            }

            /// Ask `key` from `node`, the world not turned.
            unsafe fn asks_from(&self, node: &Node, key: &CStr) -> Arc<Get> {
                let get = Arc::new(Get {
                    all: Arc::clone(&self.ended),
                    ..Get::default()
                });
                let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
                let context = Arc::into_raw(Arc::clone(&get)).cast_mut().cast();
                assert_eq!(
                    z_closure_reply(&mut closure, Some(on_reply), Some(on_done), context),
                    Z_OK
                );
                let key = view(key);
                let mut options: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut options);
                options.consolidation = z_query_consolidation_none();
                assert_eq!(
                    z_get(
                        z_session_loan(node.place()),
                        z_view_keyexpr_loan(&key),
                        core::ptr::null(),
                        z_closure_reply_move(&mut closure),
                        &mut options,
                    ),
                    Z_OK
                );
                get
            }

            /// `count` queries of the peer, kept by a queryable of the session on [`BY_HAND`], and the
            /// gets they are of.
            unsafe fn kept(&self, count: usize) -> (Vec<Arc<Get>>, Vec<Kept>, z_owned_queryable_t) {
                let kept = Arc::<std::sync::Mutex<Vec<Kept>>>::default();
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                let context = Arc::into_raw(Arc::clone(&kept)).cast_mut().cast();
                assert_eq!(
                    z_closure_query(&mut closure, Some(keeps), Some(keeps_no_more), context),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        z_session_loan(self.session.place()),
                        &mut queryable,
                        z_view_keyexpr_loan(&view(BY_HAND)),
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                self.world.turns_to_rest();
                let mut gets = Vec::new();
                for _ in 0..count {
                    gets.push(self.asks(BY_HAND));
                    self.world.turns_to_rest();
                }
                let queries = core::mem::take(&mut *kept.lock().expect("no test failed in it"));
                assert_eq!(queries.len(), count, "CONTROL: each is kept");
                (gets, queries, queryable)
            }

            /// Declare a queryable of the cache's session on `key`, answered by `callback`.
            unsafe fn answers(
                &self,
                key: &CStr,
                callback: unsafe extern "C" fn(*const z_loaned_query_t, *mut c_void),
                context: *mut c_void,
            ) -> z_owned_queryable_t {
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, Some(callback), None, context),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        z_session_loan(self.session.place()),
                        &mut queryable,
                        z_view_keyexpr_loan(&view(key)),
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                queryable
            }

            /// What the peer heard, in one, each sample from `header` on, but for what filled its link.
            fn heard_from(&self, header: usize) -> Vec<u8> {
                let heard = self.heard.lock().expect("no test failed in it");
                let of_frames = heard.iter().filter(|of| !FILLS.contains(&of.len()));
                of_frames.flat_map(|of| of[header..].to_vec()).collect()
            }

            /// The frames the cache gave up, deferred ones and periodic ones.
            unsafe fn given_up(&self) -> [u64; 2] {
                let mut counts = zext_replay_publisher_counts_t::default();
                assert_eq!(
                    zext_replay_publisher_get_counts(self.loan(), &mut counts),
                    Z_OK
                );
                [counts.deferred_overwritten, counts.periodic_replaced]
            }

            fn heard(&self) -> usize {
                self.world.turns_to_rest();
                self.heard.lock().expect("no test failed in it").len()
            }

            unsafe fn drop_the_cache(&mut self) {
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut self.cache));
                self.world.turns_to_rest();
            }

            unsafe fn end(mut self) {
                self.drop_the_cache();
                z_publisher_drop(z_publisher_move(&mut self.publisher));
                z_subscriber_drop(z_subscriber_move(&mut self.subscriber));
                self.world.end([self.session, self.peer]);
            }
        }

        /// A cache, and its serving in pieces, are refused each allocation they ask for by the code of a
        /// full heap, and one refused is made, or serves, once there is room. Turned red by an
        /// allocation that ends the program when it is refused, or by a refused serve that leaves the
        /// cache serving.
        #[test]
        fn a_full_heap_is_answered_by_the_caches_doors() {
            use wz_heap::test_heap::{each_refused, refused_at};
            // SAFETY: handles of this frame, over a session of the world's, let go of below.
            unsafe {
                let served = Served::shaped(ReplayReplyShape::Segmented, 1, 1);
                let shape = zext_replay_shape_t {
                    struct_size: size_of::<zext_replay_shape_t>(),
                    frame_max: 8,
                    depth: 1,
                    instances: 1,
                };
                let mut size = 0;
                assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
                let mut storage = alloc::vec![0u8; size];
                let mut cache = zext_owned_replay_publisher_t::null_value();
                let mut make = |cache: &mut zext_owned_replay_publisher_t| {
                    zext_replay_publisher_new_in(
                        cache,
                        storage.as_mut_ptr().cast(),
                        storage.len(),
                        z_session_loan(served.session.place()),
                        z_publisher_loan(&served.publisher),
                        &shape,
                        core::ptr::null_mut(),
                    )
                };
                let made = each_refused(&Z_OK, &Z_ERR_SYSTEM_OUT_OF_MEMORY, |given| {
                    let answer = refused_at(given, || make(&mut cache));
                    assert_eq!(
                        zext_internal_replay_publisher_check(&cache),
                        answer.0 == Z_OK
                    );
                    zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
                    answer
                });
                assert!(made > 0, "CONTROL: a cache is made on the heap");
                let (key, options) = (view(KEY), pieces());
                let serves = each_refused(&Z_OK, &Z_ERR_SYSTEM_OUT_OF_MEMORY, |given| {
                    assert_eq!(make(&mut cache), Z_OK);
                    let serve = || {
                        zext_replay_publisher_serve(
                            zext_replay_publisher_loan(&cache),
                            z_view_keyexpr_loan(&key),
                            c"/again".as_ptr(),
                            &options,
                            core::ptr::null_mut(),
                        )
                    };
                    let answer = refused_at(given, serve);
                    if answer.0 != Z_OK {
                        assert_eq!(serve(), Z_OK, "there is room again");
                    }
                    zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
                    served.world.turns_to_rest();
                    answer
                });
                assert!(serves > 0, "CONTROL: a cache serves from the heap");
                served.end();
            }
        }

        /// The queries a cache has no place for are told nothing until one of its answers is over, and
        /// are answered then in the order they came, each with what the cache holds as it begins and
        /// no error, the place of one the next one's; whoever frees the place answers none of them, a put
        /// of the program's as likely as any, and leaves that to the step that reads their link. A cache
        /// dropped meanwhile tells each an error and its final. A put goes to the peer though its queries wait, as nothing is held for one that is
        /// not answered yet. Turned red by a query refused for want of a place, by one left waiting as a
        /// place comes free or as the cache goes, by one answered in the call that freed the place, or by
        /// a put held for one that waits.
        #[test]
        fn the_queries_with_no_place_wait_for_one_in_the_order_they_came() {
            // SAFETY: handles of this frame, over sessions of the world's, let go of below.
            unsafe {
                for dropped in [false, true] {
                    let mut served = Served::new();
                    let shared = served.shared();
                    let taken = || {
                        locked(&shared.cache)
                            .as_mut()
                            .and_then(|of| of.take_place())
                    };
                    let first = taken().expect("a place");
                    assert_eq!(
                        core::iter::from_fn(taken).count(),
                        MOST_ANSWERS - 1,
                        "every place"
                    );
                    let gets = [served.ask(), served.ask(), served.ask()];
                    let told = || gets.each_ref().map(|get| get.told());
                    assert_eq!(told(), [[0; 3]; 3], "CONTROL: they wait");
                    let frame = b"live";
                    assert_eq!(
                        zext_replay_publisher_put(
                            served.loan(),
                            0,
                            served.world.now_ms(),
                            frame.as_ptr(),
                            frame.len(),
                            ZEXT_REPLAY_SEND_EVENT,
                            core::ptr::null_mut(),
                        ),
                        Z_OK
                    );
                    assert_eq!(served.heard(), 1, "held for no query that waits");
                    let before = served.ended.load(Ordering::Relaxed);
                    let frames = if dropped {
                        served.drop_the_cache();
                        [0, 1]
                    } else {
                        if let Some(cache) = locked(&shared.cache).as_mut() {
                            cache.leave_answer(first, true);
                        }
                        let sent = served.world.sends_of(&served.session);
                        shared.place_came();
                        assert_eq!(
                            served.world.sends_of(&served.session),
                            sent,
                            "answered by whoever freed the place"
                        );
                        served.world.turns_until("the queries to be answered", || {
                            served.ended.load(Ordering::Relaxed) == before + gets.len()
                        });
                        // The frame recorded first, and the one put as they waited.
                        [2, 0]
                    };
                    let each = |at: usize| [frames[0], frames[1], before + at];
                    assert_eq!(told(), [each(1), each(2), each(3)], "dropped: {dropped}");
                    drop(shared);
                    served.end();
                }
            }
        }

        /// The key of the queryable a test answers with the cache's own steps.
        const BY_HAND: &CStr = c"demo/replay/by-hand";
        /// Of each instance a link that is answered is owed the latest periodic frame, beside its events.
        const INSTANCES: u32 = 8;

        /// An answer of a cache, begun for a query of the test's, with frames put before it is over.
        struct ByHand {
            shared: Counted<Shared>,
            cache: *const zext_loaned_replay_publisher_t,
            now_ms: u64,
            /// Whether the link of the query is told apart, so its lane's run puts them.
            apart: bool,
            /// The events put, behind which is one periodic frame of each instance.
            events: usize,
            told: std::sync::Mutex<Vec<(ZResult, u8)>>,
            /// The query and its answer, until the test ends it on its own thread, where the first run
            /// is over as the call is.
            asked: std::sync::Mutex<Option<(Answer, Kept)>>,
        }

        impl ByHand {
            unsafe fn ends(&self) {
                let asked = self.asked.lock().expect("no test failed in it").take();
                let (answer, query) = asked.expect("a query, answered still");
                let settled = self.shared.over(answer, query.loan(), Told::short());
                query.let_go(settled);
            }
        }

        unsafe extern "C" fn answers_by_hand(query: *const z_loaned_query_t, context: *mut c_void) {
            let by = &*context.cast_const().cast::<ByHand>();
            let place = locked(&by.shared.cache)
                .as_mut()
                .and_then(|cache| cache.take_place());
            let (Some(answer), Some(kept)) = (place, Kept::of(query)) else {
                return;
            };
            if by.apart {
                by.shared.begin(answer, query);
            } else if let Some(cache) = locked(&by.shared.cache).as_mut() {
                cache.begin_answer(answer, 0);
            }
            for at in 0..by.events + INSTANCES as usize {
                let frame = (at as u64).to_le_bytes();
                let (instance, kind) = match at.checked_sub(by.events) {
                    None => (0, ZEXT_REPLAY_SEND_EVENT),
                    Some(instance) => (instance, ZEXT_REPLAY_SEND_PERIODIC),
                };
                let mut told = u8::MAX;
                let code = zext_replay_publisher_put(
                    by.cache,
                    instance,
                    by.now_ms,
                    frame.as_ptr(),
                    frame.len(),
                    kind,
                    &mut told,
                );
                by.told
                    .lock()
                    .expect("no test failed in it")
                    .push((code, told));
            }
            *by.asked.lock().expect("no test failed in it") = Some((answer, kept));
        }

        /// Keep each query, to be ended by the test.
        unsafe extern "C" fn keeps(query: *const z_loaned_query_t, context: *mut c_void) {
            let kept = &*context.cast_const().cast::<std::sync::Mutex<Vec<Kept>>>();
            kept.lock()
                .expect("no test failed in it")
                .extend(Kept::of(query));
        }

        unsafe extern "C" fn keeps_no_more(context: *mut c_void) {
            drop(Arc::from_raw(
                context.cast_const().cast::<std::sync::Mutex<Vec<Kept>>>(),
            ));
        }

        unsafe extern "C" fn nothing(_: *mut c_void) {}

        /// The queries of one session waited for at once, as the interface states them (`zext_spi.h`).
        const MOST_QUERIES: usize = 32;

        /// Whether the session of `query`, which it waits for in no other struct, has no place for it.
        unsafe fn is_full(query: &Kept) -> bool {
            // Stands for good, as one that is taken does.
            let node = Box::leak(Box::new(UnsafeCell::new(awaiting(
                nothing,
                ZEXT_AFTER_ANSWER_OVER,
            ))));
            zext_interface_after_answer(query.loan(), node.get()) == ZEXT_ERR_BUSY
        }

        /// Where the session waits for as many queries as it can and all but one are another's, whose
        /// finals never leave, an answer whose link has no room goes on as the one that has the last
        /// place does, and both are whole. The CONTROL is that the session has no place for the second.
        /// Turned red by a wait for room refused for want of a place, whose answer is given up here.
        #[test]
        fn an_answer_the_session_has_no_place_for_goes_on_with_another_of_the_cache() {
            // SAFETY: handles of this frame, over sessions of the world's, let go of below; the node
            // stands until each query it waits for was let go of and the world rested.
            unsafe {
                let served = Served::new();
                let shared = served.shared();
                let (gets, mut queries, mut queryable) = served.kept(MOST_QUERIES + 1);
                let anothers = queries.split_off(2);
                let node = Box::new(UnsafeCell::new(awaiting(nothing, ZEXT_AFTER_ANSWER_OVER)));
                for of in &anothers {
                    let code = zext_interface_after_answer(of.loan(), node.get());
                    assert_eq!(code, Z_OK);
                }
                for (at, query) in queries.into_iter().enumerate() {
                    assert!(at == 0 || is_full(&query), "CONTROL: no place for it");
                    let place = locked(&shared.cache)
                        .as_mut()
                        .and_then(|of| of.take_place());
                    let answer = place.expect("a place");
                    shared.begin(answer, query.loan());
                    let _ = locked(&shared.line).line_up(answer, || None::<(Kept, ())>);
                    shared.wait_for_room(answer, query, None);
                    shared.with_turn(|room| shared.go_on(room));
                }
                served.world.turns_until("the two of the cache to end", || {
                    served.ended.load(Ordering::Relaxed) == 2
                });
                for get in &gets[..2] {
                    assert_eq!(get.told()[..2], [1, 0], "the frame, and no error");
                }
                for of in anothers {
                    of.let_go(Settled::ended(Told::short()));
                }
                served.world.turns_to_rest();
                drop(node);
                drop(shared);
                z_queryable_drop(z_queryable_move(&mut queryable));
                served.end();
            }
        }

        /// Where the session waits for as many queries as it can, each the cache's own whose final has
        /// not left or each another's, an answer whose link had no room goes on once that link was
        /// looked at, none of them ended, and one that a freed place begins is not sent by whoever freed
        /// it, a put of the program's as likely as any: all are answered whole. The CONTROL is that the
        /// session has no place for the first. Turned red by a wait for room refused for want of a
        /// place, whose answer is given up, or sent by whoever freed the place.
        #[test]
        fn a_session_that_waits_for_all_it_can_goes_on_with_each_answer() {
            for anothers in [false, true] {
                // SAFETY: handles of this frame, over sessions of the world's, let go of below; the node
                // stands until each query it waits for was let go of and the world rested.
                unsafe {
                    let served = Served::new();
                    let shared = served.shared();
                    let (gets, mut queries, mut queryable) = served.kept(MOST_QUERIES + 1);
                    let first = Arc::clone(&gets[0]);
                    let mut finals = Vec::new();
                    let query = queries.remove(0);
                    let node = Box::new(UnsafeCell::new(awaiting(nothing, ZEXT_AFTER_ANSWER_OVER)));
                    for of in queries {
                        let settled = if anothers {
                            let code = zext_interface_after_answer(of.loan(), node.get());
                            assert_eq!(code, Z_OK);
                            Settled::ended(Told::short())
                        } else {
                            if let Some(cache) = locked(&shared.cache).as_mut() {
                                cache.begin_no_frame();
                            }
                            shared.end(of.loan(), Told::short())
                        };
                        finals.push((of, settled));
                    }
                    assert!(is_full(&query), "CONTROL: no place for it");

                    let taken = || {
                        locked(&shared.cache)
                            .as_mut()
                            .and_then(|of| of.take_place())
                    };
                    let answer = taken().expect("a place");
                    shared.begin(answer, query.loan());
                    let turn = locked(&shared.line).line_up(answer, || None::<(Kept, ())>);
                    assert_eq!(turn, LinedUp::Turn, "CONTROL: no answer is under way");
                    let sent = served.world.sends_of(&served.session);
                    shared.wait_for_room(answer, query, None);
                    shared.with_turn(|room| shared.go_on(room));
                    let sends = || served.world.sends_of(&served.session) - sent;
                    assert_eq!(sends(), 0, "anothers {anothers}: sent with no look");
                    let ended = |count| {
                        let what = "the answers to end";
                        let all = || served.ended.load(Ordering::Relaxed) == count;
                        served.world.turns_until(what, all);
                    };
                    ended(1);
                    assert_eq!(first.told()[..2], [1, 0], "anothers {anothers}");

                    let freed = taken().expect("a place");
                    assert_eq!(core::iter::from_fn(taken).count(), MOST_ANSWERS - 1);
                    let gets = [served.ask(), served.ask()];
                    let told = || gets.each_ref().map(|get| get.told());
                    assert_eq!(told(), [[0; 3]; 2], "CONTROL: they wait");
                    if let Some(cache) = locked(&shared.cache).as_mut() {
                        cache.leave_answer(freed, true);
                    }
                    let sent = served.world.sends_of(&served.session);
                    shared.place_came();
                    assert_eq!(
                        served.world.sends_of(&served.session),
                        sent,
                        "anothers {anothers}: answered by whoever freed the place"
                    );
                    ended(3);
                    for get in &gets {
                        assert_eq!(get.told()[..2], [1, 0], "anothers {anothers}");
                    }

                    for (of, settled) in finals {
                        of.let_go(settled);
                    }
                    ended(MOST_QUERIES + 3);
                    served.world.turns_to_rest();
                    drop(node);
                    drop(shared);
                    z_queryable_drop(z_queryable_move(&mut queryable));
                    served.end();
                }
            }
        }

        /// Another cache of the session, of one frame, whose answers the test makes by hand.
        struct AnotherCache {
            publisher: z_owned_publisher_t,
            cache: zext_owned_replay_publisher_t,
            _storage: Vec<u8>,
        }

        impl AnotherCache {
            unsafe fn of(served: &Served) -> Self {
                let session = z_session_loan(served.session.place());
                let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                let key = view(c"demo/replay/another");
                let key = z_view_keyexpr_loan(&key);
                let declared = z_declare_publisher(session, &mut publisher, key, core::ptr::null());
                assert_eq!(declared, Z_OK);
                let shape = zext_replay_shape_t {
                    struct_size: size_of::<zext_replay_shape_t>(),
                    frame_max: 8,
                    depth: 1,
                    instances: 1,
                };
                let mut size = 0;
                let sized = zext_replay_publisher_storage_size(&shape, &mut size);
                assert_eq!(sized, Z_OK);
                let mut storage = alloc::vec![0u8; size];
                let mut cache = zext_owned_replay_publisher_t::null_value();
                let made = zext_replay_publisher_new_in(
                    &mut cache,
                    storage.as_mut_ptr().cast(),
                    storage.len(),
                    session,
                    z_publisher_loan(&publisher),
                    &shape,
                    core::ptr::null_mut(),
                );
                assert_eq!(made, Z_OK);
                let (now_ms, frame) = (served.world.now_ms(), b"frame");
                let loan = zext_replay_publisher_loan(&cache);
                let recorded =
                    zext_replay_publisher_record(loan, 0, now_ms, frame.as_ptr(), frame.len());
                assert_eq!(recorded, Z_OK);
                Self {
                    publisher,
                    cache,
                    _storage: storage,
                }
            }

            unsafe fn shared(&self) -> Counted<Shared> {
                let loan = zext_replay_publisher_loan(&self.cache);
                handle_of(loan).expect("a cache").shared.clone()
            }

            unsafe fn end(mut self) {
                zext_replay_publisher_drop(zext_replay_publisher_move(&mut self.cache));
                z_publisher_drop(z_publisher_move(&mut self.publisher));
            }
        }

        /// Two caches of a session that waits for 31 queries of the program's, one place left, which an
        /// answer of the one has, and questions that wait for a place of the other: whoever frees those
        /// places, in a put of the program's as likely as any, begins the answers and sends none, and
        /// all are whole once their links were looked at. The CONTROLS are that the one has the last
        /// place and that the questions wait. Turned red by an answer sent on by whoever freed its place,
        /// the session having none to wait for its link's room: one of each question, for as long as
        /// peers ask.
        #[test]
        fn whoever_frees_a_place_beside_another_cache_answers_no_question() {
            const QUESTIONS: usize = 8;
            // SAFETY: handles of this frame, over sessions of the world's, let go of below; the node
            // stands until each query it waits for was let go of and the world rested.
            unsafe {
                let served = Served::new();
                let another = AnotherCache::of(&served);
                let (one, other) = (another.shared(), served.shared());
                let (gets, mut queries, mut queryable) = served.kept(MOST_QUERIES + 1);
                let node = Box::new(UnsafeCell::new(awaiting(nothing, ZEXT_AFTER_ANSWER_OVER)));
                let [query, unplaced] = [0; 2].map(|at| queries.remove(at));
                for of in &queries {
                    let code = zext_interface_after_answer(of.loan(), node.get());
                    assert_eq!(code, Z_OK);
                }
                let taken = || locked(&other.cache).as_mut().and_then(|of| of.take_place());
                let places = Vec::from_iter(core::iter::from_fn(taken));
                assert_eq!(places.len(), MOST_ANSWERS);
                let asked = [(); QUESTIONS].map(|()| served.asks(ASKED));
                served.world.turns_to_rest();
                let told = || asked.each_ref().map(|get| get.told());
                assert_eq!(told(), [[0; 3]; QUESTIONS], "CONTROL: they wait");

                // The world is not turned from here on, so no look brings the room the one waits for.
                let place = locked(&one.cache).as_mut().and_then(|of| of.take_place());
                let answer = place.expect("a place");
                one.begin(answer, query.loan());
                let _ = locked(&one.line).line_up(answer, || None::<(Kept, ())>);
                one.wait_for_room(answer, query, None);
                one.with_turn(|room| one.go_on(room));
                assert!(is_full(&unplaced), "CONTROL: the one has the last place");
                if let Some(cache) = locked(&other.cache).as_mut() {
                    for answer in places {
                        cache.leave_answer(answer, true);
                    }
                }
                let sent = served.world.sends_of(&served.session);
                other.place_came();
                let sends = served.world.sends_of(&served.session) - sent;
                assert_eq!(sends, 0, "answered by whoever freed the places");
                let free = core::iter::from_fn(taken).count();
                assert_eq!(free, MOST_ANSWERS - QUESTIONS, "each begun");
                served.world.turns_until("the answers to end", || {
                    served.ended.load(Ordering::Relaxed) == QUESTIONS + 1
                });
                for get in asked.iter().chain([&gets[0]]) {
                    assert_eq!(get.told()[..2], [1, 0], "the frame, and no error");
                }

                queries.push(unplaced);
                for of in queries {
                    of.let_go(Settled::ended(Told::short()));
                }
                served.world.turns_to_rest();
                drop(node);
                drop((one, other));
                z_queryable_drop(z_queryable_move(&mut queryable));
                another.end();
                served.end();
            }
        }

        /// The wait for room of an answer a full session has no place for ends with its link, and with
        /// its session: its run comes once, which gives the answer's place back or finds the cache's own
        /// drop did, and lets go of the one share of the state it holds. The CONTROL is that the session
        /// has no place for it. Turned red by a wait nothing ends, which keeps the state for good.
        #[test]
        fn a_wait_past_what_the_session_waits_for_ends_with_its_link_or_its_session() {
            for closes in [false, true] {
                // SAFETY: handles of this frame, over sessions of the world's, let go of below; the node
                // stands until each query it waits for was let go of and the sessions ended.
                unsafe {
                    let served = Served::new();
                    let shared = served.shared();
                    let (_gets, mut queries, mut queryable) = served.kept(MOST_QUERIES + 1);
                    let node = Box::new(UnsafeCell::new(awaiting(nothing, ZEXT_AFTER_ANSWER_OVER)));
                    let query = queries.remove(0);
                    for of in &queries {
                        let code = zext_interface_after_answer(of.loan(), node.get());
                        assert_eq!(code, Z_OK);
                    }
                    assert!(is_full(&query), "CONTROL: no place for it");
                    let taken = || {
                        locked(&shared.cache)
                            .as_mut()
                            .and_then(|of| of.take_place())
                    };
                    let answer = taken().expect("a place");
                    shared.begin(answer, query.loan());
                    let _ = locked(&shared.line).line_up(answer, || None::<(Kept, ())>);
                    let shares = Counted::holders(&shared);
                    shared.wait_for_room(answer, query, None);
                    shared.with_turn(|room| shared.go_on(room));
                    assert_eq!(Counted::holders(&shared), shares + 1, "CONTROL: it waits");
                    if closes {
                        assert_eq!(served.world.close(&served.session), Z_OK);
                    } else {
                        served.world.reset(&served.session);
                        let holds = || Counted::holders(&shared) < shares;
                        assert!(served.world.turn_until(holds), "nothing ends it");
                    }
                    let free = core::iter::from_fn(taken).count();
                    assert_eq!(free, MOST_ANSWERS, "closes {closes}: its place is free");
                    for of in queries {
                        of.let_go(Settled::ended(Told::short()));
                    }
                    z_queryable_drop(z_queryable_move(&mut queryable));
                    served.end();
                    assert_eq!(Counted::holders(&shared), 1, "closes {closes}: its share");
                    drop(node);
                }
            }
        }

        /// The first `frames` frames an answer by hand puts, in one.
        fn whole(frames: usize) -> Vec<u8> {
            (0..frames as u64).flat_map(u64::to_le_bytes).collect()
        }

        /// The key of the queryable inside whose callback a test ends an answer by hand.
        const ENDS: &CStr = c"demo/replay/ends";

        /// The lengths of the puts that fill a link, the last one shorter than any of a frame: a link that
        /// refused one of each has no room for a frame.
        const FILLS: [usize; 2] = [1_000, 1];

        /// The key of the queryable whose queries a test keeps, one node waiting for the end of each.
        const OTHERS: &CStr = c"demo/replay/others";

        /// An answer by hand that is ended inside a callback of the cache's session, its links full, and
        /// the other queries of that session that are waited for meanwhile.
        struct Ends {
            by: Box<ByHand>,
            world: Arc<World>,
            session: *const z_loaned_session_t,
            /// Whether a put of each length was refused before the answer ended.
            full: std::sync::Mutex<[bool; FILLS.len()]>,
            node: UnsafeCell<zext_after_answer_t>,
            others: std::sync::Mutex<Vec<Kept>>,
            /// How often `node` ran.
            ran: AtomicUsize,
            /// Asked to wait for one query more, as the answer ends, and what that was told.
            one_more: UnsafeCell<zext_after_answer_t>,
            told: std::sync::Mutex<Option<ZResult>>,
        }

        unsafe extern "C" fn counts_a_run(context: *mut c_void) {
            (*context.cast_const().cast::<AtomicUsize>()).fetch_add(1, Ordering::Relaxed);
        }

        unsafe extern "C" fn keeps_one(query: *const z_loaned_query_t, context: *mut c_void) {
            let ends = &*context.cast_const().cast::<Ends>();
            let Some(kept) = Kept::of(query) else {
                return;
            };
            (*ends.node.get()).context = core::ptr::from_ref(&ends.ran).cast_mut().cast();
            if zext_interface_after_answer(query, ends.node.get()) == Z_OK {
                ends.others.lock().expect("no test failed in it").push(kept);
            }
        }

        unsafe extern "C" fn ends_by_hand(query: *const z_loaned_query_t, context: *mut c_void) {
            let ends = &*context.cast_const().cast::<Ends>();
            ends.world.cap_sends(0);
            let mut options: z_put_options_t = core::mem::zeroed();
            z_put_options_default(&mut options);
            options.congestion_control = CONGESTION_CONTROL_BLOCK;
            let key = view(KEY);
            *ends.full.lock().expect("no test failed in it") = FILLS.map(|len| {
                (0..10_000).any(|_| {
                    let fill = alloc::vec![0; len];
                    let put = with_payload(&fill, |payload| {
                        z_put(ends.session, z_view_keyexpr_loan(&key), payload, &options)
                    });
                    put != Z_OK
                })
            });
            (*ends.one_more.get()).context = core::ptr::from_ref(&ends.ran).cast_mut().cast();
            *ends.told.lock().expect("no test failed in it") =
                Some(zext_interface_after_answer(query, ends.one_more.get()));
            ends.by.ends();
        }

        /// An event held for every link, because answers whose links cannot be told apart are under
        /// way, is counted given up once for each link that has no answer of its own and will not get
        /// it, as an event a link is owed by its own answer is.
        #[test]
        fn an_event_held_for_every_link_is_counted_once_for_each_link_that_missed_it() {
            const LINKS: usize = 8;
            const EVENTS: u8 = 6;
            // SAFETY: handles of this frame, over sessions of the world's, let go of below.
            unsafe {
                let world = World::new();
                Served::holds_sends(&world, ReplayReplyShape::FramePerSample);
                let session = world.listening();
                let peer = world.dialling();
                let others: [Node; LINKS - 1] = core::array::from_fn(|_| world.dialling());
                let served = Served::over(
                    Arc::clone(&world),
                    session,
                    peer,
                    ReplayReplyShape::FramePerSample,
                    2,
                    1,
                );
                let heards: [Box<Heard>; LINKS - 1] = core::array::from_fn(|_| Box::default());
                let key = view(KEY);
                let mut subscribers = Vec::new();
                for (node, heard) in others.iter().zip(&heards) {
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    let context = core::ptr::from_ref(&**heard).cast_mut().cast();
                    assert_eq!(
                        z_closure_sample(&mut closure, Some(on_sample), None, context),
                        Z_OK
                    );
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    assert_eq!(
                        z_declare_subscriber(
                            z_session_loan(node.place()),
                            &mut subscriber,
                            z_view_keyexpr_loan(&key),
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                        ),
                        Z_OK
                    );
                    subscribers.push(subscriber);
                }
                world.turns_to_rest();
                let nodes: Vec<&Node> = core::iter::once(&served.peer).chain(&others).collect();
                // Each link asks and stops reading, so no answer ends while the events are put.
                let gets: Vec<Arc<Get>> = nodes
                    .iter()
                    .map(|node| served.asks_from(node, ASKED))
                    .collect();
                for node in &nodes {
                    world.stop_reading(node, 0);
                }
                for _ in 0..200 {
                    world.turn();
                }
                for event in 0..EVENTS {
                    let frame = [b'e', event];
                    assert_eq!(
                        zext_replay_publisher_put(
                            served.loan(),
                            0,
                            world.now_ms(),
                            frame.as_ptr(),
                            frame.len(),
                            ZEXT_REPLAY_SEND_EVENT,
                            core::ptr::null_mut(),
                        ),
                        Z_OK
                    );
                }
                world.read_again();
                world.turns_until("the answers to end", || {
                    served.ended.load(Ordering::Relaxed) == gets.len()
                });
                world.turns_to_rest();
                let missed: Vec<usize> = core::iter::once(&served.heard)
                    .chain(&heards)
                    .map(|heard| {
                        let heard = heard.lock().expect("no test failed in it");
                        (0..EVENTS)
                            .filter(|&event| !heard.iter().any(|of| of[..] == [b'e', event]))
                            .count()
                    })
                    .collect();
                assert_eq!(
                    served.given_up(),
                    [missed.iter().sum::<usize>() as u64, 0],
                    "missed by each link: {missed:?}"
                );
                for mut subscriber in subscribers {
                    z_subscriber_drop(z_subscriber_move(&mut subscriber));
                }
                served.end();
            }
        }

        /// What was held for every link while a query was answered reaches a link with no room, though the
        /// answer ends on the thread that reads the session, which waits for no room, its asker's link
        /// gone, and though the session waits for as many other queries as it may: each frame once and in
        /// order, and none given up. The CONTROLS are that the frames are held as the asker is gone, that
        /// the link is full, and that the session waits for one query more in the one case and not in the
        /// other. Turned red by an end that puts them as any other put, which such a thread gives up where
        /// a link is full, or by a query of the asker's that is let go of and not over, its link gone, which
        /// what waits for it then waits on.
        #[test]
        fn what_an_answer_held_reaches_a_full_link_behind_its_end() {
            const EVENTS: usize = 3;
            const FRAMES: usize = EVENTS + INSTANCES as usize;
            let shapes = [
                ReplayReplyShape::FramePerSample,
                ReplayReplyShape::Segmented,
            ];
            let each = shapes
                .into_iter()
                .flat_map(|shape| [(shape, 0), (shape, MOST_QUERIES)]);
            for (shape, others) in each {
                let case = std::format!("{shape:?}, {others} others waited for");
                // SAFETY: handles of this frame, over sessions of the world's, let go of below; what the
                // queryables are lent outlives them, and the nodes run for each query before it goes.
                unsafe {
                    let world = World::new();
                    Served::holds_sends(&world, shape);
                    let session = world.listening();
                    let peer = world.dialling();
                    let asker = world.dialling();
                    let served =
                        Served::over(Arc::clone(&world), session, peer, shape, 8, INSTANCES);
                    let ends = Ends {
                        by: Box::new(ByHand {
                            shared: served.shared(),
                            cache: served.loan(),
                            now_ms: world.now_ms(),
                            apart: false,
                            events: EVENTS,
                            told: std::sync::Mutex::default(),
                            asked: std::sync::Mutex::default(),
                        }),
                        world: Arc::clone(&world),
                        session: z_session_loan(served.session.place()),
                        full: std::sync::Mutex::default(),
                        node: UnsafeCell::new(awaiting(counts_a_run, ZEXT_AFTER_ANSWER_OVER)),
                        others: std::sync::Mutex::default(),
                        ran: AtomicUsize::new(0),
                        one_more: UnsafeCell::new(awaiting(counts_a_run, ZEXT_AFTER_ANSWER_OVER)),
                        told: std::sync::Mutex::default(),
                    };
                    let by_hand = core::ptr::from_ref(&*ends.by).cast_mut().cast();
                    let context = core::ptr::from_ref(&ends).cast_mut().cast();
                    let mut queryables = [
                        served.answers(BY_HAND, answers_by_hand, by_hand),
                        served.answers(ENDS, ends_by_hand, context),
                        served.answers(OTHERS, keeps_one, context),
                    ];
                    world.turns_to_rest();
                    for _ in 0..others {
                        let _other = served.asks_from(&asker, OTHERS);
                        world.turns_to_rest();
                    }
                    let kept = || ends.others.lock().expect("no test failed in it").len();
                    assert_eq!(kept(), others, "CONTROL: {case}");
                    let _asked = served.asks_from(&asker, BY_HAND);
                    world.turns_to_rest();
                    assert_eq!(world.close(&asker), Z_OK);
                    world.turns_to_rest();
                    let puts: Vec<_> = ends.by.told.lock().expect("no test failed in it").clone();
                    assert!(
                        puts.len() == FRAMES
                            && puts
                                .iter()
                                .all(|&(code, told)| code == Z_OK && told != ZEXT_REPLAY_SENT)
                            && served.heard() == 0,
                        "CONTROL: held as the asker is gone, {case}: {puts:?}"
                    );
                    let _told = served.asks(ENDS);
                    world.turns_until("the answer to end", || {
                        ends.by
                            .asked
                            .lock()
                            .expect("no test failed in it")
                            .is_none()
                    });
                    let full = *ends.full.lock().expect("no test failed in it");
                    assert_eq!(full, [true; FILLS.len()], "CONTROL: a full link, {case}");
                    let one_more = if others == 0 { Z_OK } else { ZEXT_ERR_BUSY };
                    let told = *ends.told.lock().expect("no test failed in it");
                    assert_eq!(told, Some(one_more), "CONTROL: {case}");
                    world.take_sends_whole();
                    world.turns_to_rest();
                    let header = match shape {
                        ReplayReplyShape::FramePerSample => 0,
                        ReplayReplyShape::Segmented => PIECE_HEADER,
                    };
                    assert_eq!(
                        (served.heard_from(header), served.given_up()),
                        (whole(FRAMES), [0, 0]),
                        "{case}"
                    );
                    for other in ends.others.lock().expect("no test failed in it").drain(..) {
                        other.let_go(Settled::ended(Told::short()));
                    }
                    world.turns_to_rest();
                    let ran = ends.ran.load(Ordering::Relaxed);
                    assert_eq!(
                        ran,
                        others.max(1),
                        "a run for each query waited for, {case}"
                    );
                    for queryable in &mut queryables {
                        z_queryable_drop(z_queryable_move(queryable));
                    }
                    world.let_go(asker);
                    served.end();
                }
            }
        }

        /// Whatever of the library puts in a run goes on past the count of the run's puts, though every
        /// link has room: what a link is owed and what every link is, in whole frames and in pieces, the
        /// count ending between two of a frame, and what is left as the cache is dropped while such a
        /// run is to come again. Each frame reaches the peer once and in order, and none is given up. The
        /// CONTROLS are that the frames were held, and that a run stopped with some of them left. Turned
        /// red by a put refused for the count that is taken for one that failed, or, as the cache goes,
        /// for one a link may have.
        #[test]
        fn every_run_goes_on_past_the_count_of_its_puts() {
            use wz_session_core::caps::REPLAY_DEPTH_MAX;
            let events = REPLAY_DEPTH_MAX / 2;
            let frames = events + INSTANCES as usize;
            let shapes = [
                ReplayReplyShape::FramePerSample,
                ReplayReplyShape::Segmented,
            ];
            let each = shapes.into_iter().flat_map(|shape| {
                [(false, false), (false, true), (true, false), (true, true)]
                    .map(|(apart, dropped)| (shape, apart, dropped))
            });
            for (shape, apart, dropped) in each {
                let case = std::format!("{shape:?}, a link apart: {apart}, dropped: {dropped}");
                // SAFETY: handles of this frame, over sessions of the world's, let go of below; what
                // the queryable is lent outlives it.
                unsafe {
                    let depth = u32::try_from(REPLAY_DEPTH_MAX).expect("a depth");
                    let mut served = Served::shaped(shape, depth, INSTANCES);
                    let by = Box::new(ByHand {
                        shared: served.shared(),
                        cache: served.loan(),
                        now_ms: served.world.now_ms(),
                        apart,
                        events,
                        told: std::sync::Mutex::default(),
                        asked: std::sync::Mutex::default(),
                    });
                    let context = core::ptr::from_ref(&*by).cast_mut().cast();
                    let mut queryable = served.answers(BY_HAND, answers_by_hand, context);
                    served.world.turns_to_rest();
                    let _get = served.asks(BY_HAND);
                    served.world.turns_to_rest();
                    by.ends();
                    let mut lanes = each_answer(u32::MAX).filter_map(|at| by.shared.lanes.get(at));
                    assert!(
                        by.shared.comes_again.load(Ordering::Relaxed)
                            || lanes.any(|lane| lane.waits.get().is_some()),
                        "CONTROL: a run stopped with frames left, {case}"
                    );
                    if dropped {
                        served.drop_the_cache();
                    }
                    served.world.turns_to_rest();
                    let mut held = alloc::vec![(Z_OK, ZEXT_REPLAY_DEFERRED); events];
                    held.resize(frames, (Z_OK, ZEXT_REPLAY_HELD));
                    assert_eq!(
                        *by.told.lock().expect("no test failed in it"),
                        held,
                        "{case}"
                    );
                    let header = match shape {
                        ReplayReplyShape::FramePerSample => 0,
                        ReplayReplyShape::Segmented => PIECE_HEADER,
                    };
                    assert_eq!(served.heard_from(header), whole(frames), "{case}");
                    if !dropped {
                        assert_eq!(served.given_up(), [0, 0], "{case}");
                    }
                    z_queryable_drop(z_queryable_move(&mut queryable));
                    served.end();
                }
            }
        }

        /// What every link is owed, left by the end of the last answer with no lane to whoever has the
        /// room it goes out from, is put by the lane's run that had it, though nothing asks for another
        /// run. The CONTROL is what is owed as that answer ends. Turned red by a run that looks for what
        /// its own link is owed alone once it is through: the frame waits then for an answer that may
        /// never come.
        #[cfg(feature = "multi-thread")]
        #[test]
        fn a_lanes_run_puts_what_was_left_to_it_for_every_link() {
            // SAFETY: handles of this frame, over sessions of the world's, let go of below.
            unsafe {
                let served = Served::new();
                let shared = served.shared();
                // One answer whose link has a lane, and one whose link cannot be told apart.
                let answer = {
                    let mut cache = locked(&shared.cache);
                    let cache = cache.as_mut().expect("a cache");
                    let [apart, other] = [7, 0].map(|link| {
                        let answer = cache.take_place().expect("a place");
                        cache.begin_answer(answer, link);
                        answer
                    });
                    assert_ne!(apart, other);
                    apart
                };
                let lane = shared.lanes.get(answer).expect("a lane");
                lane.awaits()
                    .store(ZEXT_AFTER_ANSWER_LINK, Ordering::Relaxed);
                let mut told = u8::MAX;
                let frame = b"held";
                assert_eq!(
                    zext_replay_publisher_put(
                        served.loan(),
                        0,
                        served.world.now_ms(),
                        frame.as_ptr(),
                        frame.len(),
                        ZEXT_REPLAY_SEND_EVENT,
                        &mut told,
                    ),
                    Z_OK
                );
                assert_eq!(told, ZEXT_REPLAY_DEFERRED);
                let owed = || {
                    locked(&shared.cache)
                        .as_ref()
                        .is_some_and(ReplayPublisher::is_due_to_all)
                };
                let room = locked(&shared.release);
                shared.count_answer_over(false);
                shared.release_held(false);
                shared.ask_due();
                drop(room);
                assert_eq!((served.heard(), owed()), (0, true), "CONTROL: left");
                assert!(!shared.run_lane(lane, answer), "its answer goes on");
                assert_eq!((served.heard(), owed()), (1, false));
                if let Some(cache) = locked(&shared.cache).as_mut() {
                    cache.link_gone(answer);
                }
                drop(shared);
                served.end();
            }
        }
    }

    /// The storage a cache takes is the rings, what is kept of them and two frames' room, less what
    /// the handle holds of its answers and of the links it keeps apart, which are as many as the frames
    /// kept for them pay for, four at least. Turned red by a size that leaves the rooms out, one that
    /// wraps below them, or by links no storage was given up for.
    #[test]
    fn the_storage_size_is_the_rings_and_what_the_answers_need_and_zero_for_a_shape_refused() {
        /// As many links as lie between the fewest a cache keeps and the most.
        const LINKS: usize = usize::midpoint(LINKS_LEAST, MOST_ANSWERS);
        /// The frame that pays for them on this target: one and a word, three times.
        const FRAME: usize = LINKS * size_of::<Lane>() / 3 - size_of::<usize>();
        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: FRAME,
            depth: 3,
            instances: 2,
        };
        let model = shape_of(&shape);
        let small = Shape {
            frame_max: 1,
            ..model
        };
        assert_eq!(
            storage_bytes_of(&small),
            small
                .storage_bytes()
                .map(|rings| rings + small.kept_cell() + 2),
            "too small to keep more than a frame"
        );
        assert_eq!(beside_of(&small).map(|beside| beside.links), Some(4));
        let large = Shape {
            frame_max: 10_000,
            ..model
        };
        assert_eq!(
            beside_of(&large).map(|beside| beside.links),
            Some(MOST_ANSWERS)
        );
        let mut out = usize::MAX;
        // SAFETY: a local shape and out, and null ones.
        unsafe {
            assert_eq!(zext_replay_publisher_storage_size(&shape, &mut out), Z_OK);
            // A frame and a word for five of the six cells, for each instance and for half a ring.
            let each = FRAME + size_of::<usize>();
            assert_eq!(beside_of(&model).map(|beside| beside.links), Some(LINKS));
            let kept = 8 * each - IN_THE_ROWS - LINKS * size_of::<Lane>();
            assert_eq!(out, model.storage_bytes().unwrap() + kept + 2 * FRAME);
            out = usize::MAX;
            assert_eq!(
                zext_replay_publisher_storage_size(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(out, 0);
            assert_eq!(
                zext_replay_publisher_storage_size(&shape, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            for none in [
                zext_replay_shape_t { depth: 0, ..shape },
                zext_replay_shape_t {
                    instances: 0,
                    ..shape
                },
                zext_replay_shape_t {
                    frame_max: 0,
                    ..shape
                },
            ] {
                out = usize::MAX;
                assert_eq!(
                    zext_replay_publisher_storage_size(&none, &mut out),
                    Z_EINVAL
                );
                assert_eq!(out, 0);
            }
            let past = zext_replay_shape_t {
                frame_max: usize::MAX,
                ..shape
            };
            out = usize::MAX;
            assert_eq!(
                zext_replay_publisher_storage_size(&past, &mut out),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(out, 0);
        }
    }

    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_cache_with_no_session_is_refused_and_leaves_the_gravestone() {
        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: 4,
            depth: 1,
            instances: 1,
        };
        let mut storage = [0u8; 64];
        let mut stale = 0u8;
        // SAFETY: every pointer is null or a local the call may write; no session is named.
        unsafe {
            let mut this = zext_owned_replay_publisher_t {
                handle: core::ptr::addr_of_mut!(stale).cast::<c_void>(),
            };
            assert_eq!(
                zext_replay_publisher_new_in(
                    &mut this,
                    storage.as_mut_ptr().cast(),
                    storage.len(),
                    core::ptr::null(),
                    core::ptr::null(),
                    &shape,
                    core::ptr::null_mut()
                ),
                Z_ERR_NULL
            );
            assert!(!zext_internal_replay_publisher_check(&this));
            let mut phase = u8::MAX;
            assert_eq!(
                zext_replay_publisher_get_phase(zext_replay_publisher_loan(&this), &mut phase),
                Z_ERR_NULL
            );
            assert_eq!(phase, 0);
            assert_eq!(
                zext_replay_publisher_get_phase(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_replay_publisher_record(
                    zext_replay_publisher_loan(&this),
                    0,
                    0,
                    b"x".as_ptr(),
                    1
                ),
                Z_ERR_NULL
            );
            zext_replay_publisher_drop(zext_replay_publisher_move(&mut this));
            zext_replay_publisher_drop(core::ptr::null_mut());
        }
    }
}
