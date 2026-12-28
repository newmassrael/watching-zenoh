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
//! The rings are the program's byte area, `zext_replay_publisher_storage_size` long, which the
//! cache writes when it is made and owns until it is dropped. Past the rings the same area holds
//! what an answer is copied into, so an answer allocates nothing: the order of the cells, a copy of
//! every frame, and one frame's room the held sends are released through, which is no answer's. The
//! cache is bound to the session it
//! is made on and to the publisher it puts the message on; the program keeps both until it drops
//! the cache, and drops the cache before it undeclares the publisher or drops the session.
//!
//! # Threads
//!
//! One cache may be called from several threads, each door under its lock. A query is answered on
//! the thread the session hands it to: the snapshot is taken under the lock and the replies are sent
//! after it is let go. An answer is over once its final has left, which is after the queryable's
//! callback returned ([`zext_interface_after_answer`]), and that run is told whether the final left
//! behind the whole of it (`ZEXT_AFTER_ANSWER_CUT`): the held sends go out once the last one is,
//! before any later send, so whoever reads the final of an answer has the whole of it, and what
//! comes behind it is live. They go out on the thread that found the answer over, one thread at a
//! time. That thread may be the session's reader, which waits for no room, so the frame a link had
//! no room for stays first ([`Pending`]) and the same run comes again once the link has room or is
//! gone (`ZEXT_AFTER_ANSWER_PUTS`). One that no link can take is counted as given up.
//!
//! # An answer its link has no room for
//!
//! A reply made inside a callback is refused once the session holds all it may for the link. The
//! cache then keeps the query ([`Kept`]) and where its answer stands ([`Rest`]), and goes on from
//! there each time the session has room again, outside the callback, on the thread that found it. The
//! area holds one snapshot, so a query that comes meanwhile waits for its turn ([`AnswerLine`]). An
//! answer that cannot be finished is given up ([`Told::short`]): its session tells the requester an
//! error and then the final, both kept for the link as any reply is, for as long as the link lives.
//! Each answer whose final did not leave behind the whole of it, the link that ended before it
//! included, is counted in `answers_short`.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::ToString;
use alloc::sync::Arc;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::mem::{align_of, size_of, ManuallyDrop};
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::lent::Lent;
use wz_app_frame::segment_sender::{Cut, Rollover, SegmentSender, SplitError};
use wz_session_core::policy::ReplayReplyShape;
use wz_session_core::replay_publisher::{
    AnswerLine, AnswerPlace, CreateRefused, Dispatch, Phase, RecordRefused, ReplayPublisher,
    SendKind, Shape,
};

use crate::abi::{
    z_loaned_keyexpr_t, z_moved_bytes_t, z_owned_bytes_t, z_owned_string_t, z_view_keyexpr_t,
};
use crate::bytes::{z_bytes_copy_from_buf, z_bytes_move};
use crate::e2e::{
    bytes_arg, clear_refusal, keyexpr_text, locked, session_facts, utf8_arg, write_refusal,
    ReplayPolicies, ThreadsMutex,
};
use crate::ext_interface::{
    zext_after_answer_t, zext_interface_after_answer, zext_interface_declare_history_queryable,
    ZEXT_AFTER_ANSWER_CUT, ZEXT_AFTER_ANSWER_OVER, ZEXT_AFTER_ANSWER_OVER_SHORT,
    ZEXT_AFTER_ANSWER_PUTS, ZEXT_AFTER_ANSWER_ROOM,
};
use crate::ffi::{guard_val, guarded};
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::option_defaults::{defaults, write_defaults, Defaults};
use crate::piece_put::PiecePuts;
use crate::pubsub::z_loaned_publisher_t;
use crate::query::{
    z_closure_query, z_closure_query_move, z_loaned_query_t, z_owned_closure_query_t,
    z_owned_query_t, z_owned_queryable_t, z_query_clone, z_query_drop, z_query_keyexpr,
    z_query_loan, z_query_move, z_query_reply, z_queryable_move, z_undeclare_queryable,
};
use crate::refusal_slot::tell_refusal;
use crate::replay_subscriber::quota_of_count;
use crate::result::{
    ZResult, ZEXT_ERR_BUSY, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL,
    Z_ERR_SESSION_CLOSED, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::session::z_loaned_session_t;
use crate::sized::{Out, SizedOut};

/// What a frame a publisher puts is.
pub type zext_replay_kind_t = u8;
/// A send of a message sent on a period: while sends are held, only the latest of its instance
/// is kept.
pub const ZEXT_REPLAY_SEND_PERIODIC: zext_replay_kind_t = 0;
/// A send of an event: while sends are held, it waits in a queue of max(1, depth/2).
pub const ZEXT_REPLAY_SEND_EVENT: zext_replay_kind_t = 1;

/// What a put did.
pub type zext_replay_dispatch_t = u8;
/// The frame went out.
pub const ZEXT_REPLAY_SENT: zext_replay_dispatch_t = 0;
/// A periodic frame is held as its instance's latest.
pub const ZEXT_REPLAY_HELD: zext_replay_dispatch_t = 1;
/// A periodic frame is held, and the one it replaced will not go out.
pub const ZEXT_REPLAY_HELD_REPLACED: zext_replay_dispatch_t = 2;
/// An event frame waits in the queue.
pub const ZEXT_REPLAY_DEFERRED: zext_replay_dispatch_t = 3;
/// An event frame waits in the queue, which gave up its oldest frame for it.
pub const ZEXT_REPLAY_DEFERRED_OVERWROTE: zext_replay_dispatch_t = 4;

/// Where a publisher's cache, or a subscriber's round (`crate::replay_subscriber`), stands.
pub type zext_replay_phase_t = u8;
/// No answer is in progress, and nothing held is waiting.
pub const ZEXT_REPLAY_SERVING_IDLE: zext_replay_phase_t = 0;
/// An answer is in progress.
pub const ZEXT_REPLAY_SERVING_ANSWERING: zext_replay_phase_t = 1;
/// The last answer ended and the held frames are going out.
pub const ZEXT_REPLAY_SERVING_RELEASING: zext_replay_phase_t = 2;
/// What `zext_replay_publisher_get_phase` answers for a null cache or the gravestone.
pub const ZEXT_REPLAY_NO_CACHE: zext_replay_phase_t = 255;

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
unsafe impl crate::sized_in::SizedIn for zext_replay_shape_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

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
    /// Held event frames given up: the queue was full, or the put was refused as the frame went out.
    pub deferred_overwritten: u64,
    /// Held periodic frames that did not go out: replaced by a later one, or refused so.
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
unsafe impl SizedOut for zext_replay_publisher_counts_t {
    const BASE: usize = core::mem::offset_of!(Self, answers_short);
}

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
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    pub segment_profile: *const c_char,
    pub segment_values: *const c_char,
    pub first_transfer: u64,
    pub chunk_bytes: usize,
    /// Zero: the size a whole number of 8 bytes on a 32-bit target, where it has 4 bytes; none
    /// on a 64-bit one.
    pub reserved_tail: [u8; 8 - core::mem::size_of::<usize>()],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_replay_serve_options_t, segment_profile) == 8);
    assert!(offset_of!(zext_replay_serve_options_t, segment_values) == 8 + W);
    assert!(offset_of!(zext_replay_serve_options_t, first_transfer) == 8 + 2 * W);
    assert!(offset_of!(zext_replay_serve_options_t, chunk_bytes) == 16 + 2 * W);
    assert!(offset_of!(zext_replay_serve_options_t, reserved_tail) == 16 + 3 * W);
    assert!(size_of::<zext_replay_serve_options_t>() == 24 + 2 * W);
};

impl Default for zext_replay_serve_options_t {
    /// No profile, no values, the first transfer 0 and no chunk, in a struct of this build's size.
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: core::mem::size_of::<Self>(),
            segment_profile: core::ptr::null(),
            segment_values: core::ptr::null(),
            first_transfer: 0,
            chunk_bytes: 0,
        }
    }
}

impl zext_replay_serve_options_t {
    /// Whether every reserved byte is zero, as the program must leave it.
    fn reserved_zero(&self) -> bool {
        self.reserved_size
            .iter()
            .chain(&self.reserved_tail)
            .all(|byte| *byte == 0)
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are the defaults.
unsafe impl crate::sized_in::SizedIn for zext_replay_serve_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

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
    /// The cache; `None` once the program dropped it, so a query that comes after reads nothing of
    /// the program's storage.
    cache: ThreadsMutex<Option<ReplayPublisher<'static>>>,
    /// The segment sender of a `segmented` answer, once the cache serves.
    segments: ThreadsMutex<Option<SegmentSender>>,
    /// The segment sender of the live sends under `segmented`, numbering its transfers apart from
    /// the answers', once the cache serves.
    live_segments: ThreadsMutex<Option<SegmentSender>>,
    chunk_bytes: ThreadsMutex<usize>,
    shape: ReplayReplyShape,
    /// Whether an answer is under way, and the queries that wait for theirs. Never held while a reply
    /// is sent.
    line: ThreadsMutex<AnswerLine<Kept>>,
    /// The answer under way, in the region of the program's storage it is copied into.
    turn: ThreadsMutex<Turn<'static>>,
    /// The number of the thread that has the turn, 0 for none.
    answering: AtomicUsize,
    /// The held frame that goes out, held by the thread that sends them.
    release: ThreadsMutex<Release<'static>>,
    /// The number of the thread that sends what was held, 0 for none: the one that holds `release`.
    releasing: AtomicUsize,
    /// The run [`after_final`] ended for want of room on a link, so the next one is that run again.
    /// Written by those runs alone, of which a session has one at a time until it is through.
    comes_again: AtomicBool,
    /// The program's publisher, as its loan reads.
    publisher: z_loaned_publisher_t,
    /// What the session runs behind the final of each answer in progress ([`after_final`]), one for
    /// all of them; each holds a share of the state until it ran. Its `run`, `context` and `awaits`
    /// are written before the cache serves, and the rest is the session's, as of the two below.
    after: UnsafeCell<zext_after_answer_t>,
    /// The same for an answer given up, whose requester is told an error before the final.
    short: UnsafeCell<zext_after_answer_t>,
    /// What the session runs once it has room to go on with the answer under way ([`after_room`]).
    room: UnsafeCell<zext_after_answer_t>,
}

// SAFETY: the publisher's words are the handle of a publisher the program keeps declared while
// the cache lives, and a put through them is a door pico lets any thread call; everything else is
// behind a lock.
unsafe impl Send for Shared {}
// SAFETY: as for `Send`: the only fields read without a lock are the publisher's handle, which no
// door writes, and what the session runs after an answer, which it writes under a lock of its own.
unsafe impl Sync for Shared {}

/// The region of the program's storage a held frame is copied into as it goes out, and the frame there
/// that waits for a link.
struct Release<'a> {
    room: &'a mut [u8],
    pending: Option<Pending>,
}

/// A held frame taken from the cache that did not go whole.
struct Pending {
    len: usize,
    kind: SendKind,
    /// Where its pieces stopped, once some went.
    cut: Option<Cut>,
}

/// The region of the program's storage past the rings that an answer is copied into: the order of
/// the ring cells an answer lists, the length of each frame it copies and a copy of every frame in
/// that order. The replies go out
/// after the cache's lock is let go, while a record may write the rings, so the answer reads its
/// copy; it lies in the storage the program sized (`zext_replay_publisher_storage_size`), so an
/// answer allocates nothing. One answer at a time holds it.
///
/// zenoh-pico answers its cache the same way: one outbox for each cache, held for the whole answer,
/// and the cache's own lock only while the samples are copied into it
/// (`vendor/zenoh-pico/src/collections/advanced_cache.c` @
/// `res = _z_mutex_lock(&cache->_outbox_mutex);`), so its answers run one at a time and a send
/// is cached while one is replied. zenoh-ext replies under a read lock of its cache
/// (`zenoh-ext/src/advanced_cache.rs` @ `if let Ok(queue) = cache.read() {`): its answers run
/// side by side, and a send waits for them to end before it is cached.
struct AnswerArea<'a> {
    order: &'a mut [usize],
    lens: &'a mut [usize],
    frames: &'a mut [u8],
    frame_max: usize,
}

impl<'a> AnswerArea<'a> {
    /// The most bytes the words' alignment skips at the start of the area.
    const WORD_SLACK: usize = align_of::<usize>() - 1;

    /// The bytes an area for `shape` takes and one frame's room past it, which the held frames are
    /// released through, with the slack that aligns the words wherever the program's storage
    /// starts; `None` when the count overflows.
    fn bytes(shape: &Shape) -> Option<usize> {
        let cells = shape.instances.checked_mul(shape.depth)?;
        let words = cells.checked_mul(2)?.checked_mul(size_of::<usize>())?;
        let copies = cells.checked_add(1)?.checked_mul(shape.frame_max)?;
        words.checked_add(copies)?.checked_add(Self::WORD_SLACK)
    }

    /// The area over `storage`, its words and its copies zero, and the room the held frames are
    /// released through; `None` when `storage` is shorter than [`Self::bytes`] of `shape`.
    fn over(mut storage: Lent<'a>, shape: &Shape) -> Option<(Self, &'a mut [u8])> {
        let cells = shape.ring_cells();
        let area = Self {
            order: storage.carve(cells, || 0)?,
            lens: storage.carve(cells, || 0)?,
            frames: storage.carve(cells.checked_mul(shape.frame_max)?, || 0)?,
            frame_max: shape.frame_max,
        };
        Some((area, storage.carve(shape.frame_max, || 0)?))
    }

    /// Begin an answer of `cache` and copy each frame it lists into the area, in its order: how
    /// many.
    fn snapshot(&mut self, cache: &mut ReplayPublisher<'_>) -> usize {
        let listed = cache.begin_answer(self.order);
        let rows = self.order.iter().take(listed).zip(self.lens.iter_mut());
        for (slot, (&cell, len)) in rows.enumerate() {
            let frame = cache.frame(cell);
            // Each slot's copy has `frame_max` bytes, which a frame of the cache does not pass.
            let copy = slot
                .checked_mul(self.frame_max)
                .and_then(|at| self.frames.get_mut(at..at.checked_add(frame.len())?));
            *len = match copy {
                Some(copy) => {
                    copy.copy_from_slice(frame);
                    frame.len()
                }
                None => 0,
            };
        }
        listed
    }

    /// The copy of the `slot`th frame of the last snapshot.
    fn frame(&self, slot: usize) -> &[u8] {
        let len = self.lens.get(slot).copied().unwrap_or(0);
        slot.checked_mul(self.frame_max)
            .and_then(|at| self.frames.get(at..at.checked_add(len)?))
            .unwrap_or_default()
    }
}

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
        (z_query_clone(&mut kept, query) == Z_OK).then_some(Self(kept))
    }

    fn loan(&self) -> *const z_loaned_query_t {
        // SAFETY: a query this holds.
        unsafe { z_query_loan(&self.0) }
    }

    fn let_go(mut self, _settled: Settled) {
        // SAFETY: a query this holds, let go of once.
        unsafe { z_query_drop(z_query_move(&mut self.0)) };
    }
}

/// How far the answer to a query stands: which frames of the snapshot went, or that it was given up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rest {
    Frames {
        /// How many the snapshot lists.
        listed: usize,
        /// How many of them went whole.
        sent: usize,
        /// Where the pieces of the next one stopped, once some went.
        cut: Option<Cut>,
    },
    GivenUp,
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
        /// Every frame `rest` counts went, which the final alone says; `None` while one did not.
        pub(super) fn whole(rest: &Rest) -> Option<Self> {
            matches!(rest, Rest::Frames { listed, sent, .. } if sent == listed)
                .then_some(Self { whole: true })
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

/// The answer under way. Used by the one thread that sends it, whose number `Shared::answering` is,
/// and by none while the session is waited for.
struct Turn<'a> {
    area: AnswerArea<'a>,
    /// Where the answer stands.
    rest: Rest,
    /// The query it answers, once its callback returned.
    asked: Option<Kept>,
}

impl Turn<'_> {
    /// Begin an answer of `cache`: its snapshot, or one given up of a cache the program dropped.
    fn begin(&mut self, cache: &ThreadsMutex<Option<ReplayPublisher<'_>>>) {
        self.rest = match locked(cache).as_mut() {
            Some(cache) => Rest::Frames {
                listed: self.area.snapshot(cache),
                sent: 0,
                cut: None,
            },
            None => Rest::GivenUp,
        };
    }
}

/// Why a frame did not go whole.
enum Stop {
    /// The session refused a reply; the pieces of the frame stopped at the cut.
    Refused(Option<Cut>),
    /// The frame can never go: the program dropped the cache, or no splitter takes the frame.
    Never,
}

/// The bytes of storage a cache of `shape` takes: the rings and the answer's area; `None` when the
/// count overflows.
fn storage_bytes_of(shape: &Shape) -> Option<usize> {
    shape
        .storage_bytes()?
        .checked_add(AnswerArea::bytes(shape)?)
}

/// Behind a handle: the shared state, the session it was made on, and the queryable once it
/// serves.
struct Handle {
    shared: Arc<Shared>,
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

/// The text of a refusal to make a cache.
fn create_text(refusal: CreateRefused) -> &'static CStr {
    match refusal {
        CreateRefused::DepthOutOfRange => c"depth: 1 to the session's REPLAY_DEPTH_MAX",
        CreateRefused::NoInstance => c"instances: at least 1",
        CreateRefused::FrameMaxOutOfRange => c"frame_max: at least 1 and below 2^32 - 1",
        CreateRefused::TooLarge => c"the shape's storage does not fit the address space",
        CreateRefused::StorageShort => {
            c"storage: shorter than zext_replay_publisher_storage_size gives"
        }
    }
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
fn phase_code(phase: Phase) -> zext_replay_phase_t {
    match phase {
        Phase::Idle => ZEXT_REPLAY_SERVING_IDLE,
        Phase::Serving => ZEXT_REPLAY_SERVING_ANSWERING,
        Phase::Releasing => ZEXT_REPLAY_SERVING_RELEASING,
    }
}

/// Copy `bytes` into an owned payload, moved into `put`.
///
/// # Safety
/// `put` is a door that consumes the moved payload on every path.
unsafe fn with_payload(bytes: &[u8], put: impl FnOnce(*mut z_moved_bytes_t) -> ZResult) -> ZResult {
    // All zero is the gravestone.
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
    if copied != Z_OK {
        return copied;
    }
    put(z_bytes_move(&mut payload))
}

impl Shared {
    /// Put `frame` on the program's publisher: as it is under `frame-per-sample`, as the pieces of
    /// the live segment sender under `segmented`, from `cut` on. What the puts answer: `Z_OK`, or the
    /// code of the first one a peer missed that another took (`crate::piece_put`). Refused, the
    /// code, and where the pieces stopped. A `held` frame lies in the program's storage, which nothing is read of once a
    /// callback of one of its puts dropped the cache.
    fn put(
        &self,
        frame: &[u8],
        cut: Option<Cut>,
        held: bool,
    ) -> Result<ZResult, (ZResult, Option<Cut>)> {
        let pieces = PiecePuts::new();
        let put_one = |bytes: &[u8]| -> Result<(), ZResult> {
            let mut put = Ok(());
            // SAFETY: the program keeps its publisher declared while the cache lives (the module
            // doc), and the put consumes the payload on every path.
            let copied = unsafe {
                with_payload(bytes, |payload| {
                    put = pieces.put(&self.publisher, payload, core::ptr::null());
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
        if self.shape == ReplayReplyShape::FramePerSample {
            return match put_one(frame) {
                Ok(()) => Ok(pieces.answer(Z_OK)),
                Err(code) => Err((code, None)),
            };
        }
        let chunk = *locked(&self.chunk_bytes);
        let mut live = locked(&self.live_segments);
        let Some(sender) = live.as_mut() else {
            return Err((Z_EINVAL, None));
        };
        let split = match cut {
            Some(cut) => sender.split_rest(frame, chunk, cut, put_one),
            None => sender.split(frame, chunk, put_one),
        };
        match split {
            Ok(_) => Ok(pieces.answer(Z_OK)),
            Err(SplitError::Emit {
                error,
                transfer,
                sent,
                ..
            }) => Err((error, Some(Cut { transfer, sent }))),
            Err(SplitError::Refused(_)) => Err((Z_EINVAL, None)),
        }
    }

    /// Whether a send can go out in the shape the cache answers in: always under
    /// `frame-per-sample`, and under `segmented` once the cache serves and has its pieces' profile.
    fn can_send(&self) -> bool {
        self.shape == ReplayReplyShape::FramePerSample || locked(&self.live_segments).is_some()
    }

    /// An answer is over, `cut` or not: end it, and when it was the last, send what was held by
    /// ordinary puts.
    fn end_answer(&self, cut: bool) {
        self.count_answer_over(cut);
        self.release_held(false);
    }

    /// End one answer in the cache, counted as short where it was `cut`.
    fn count_answer_over(&self, cut: bool) {
        if let Some(cache) = locked(&self.cache).as_mut() {
            if cut {
                cache.answer_was_short();
            }
            cache.end_answer();
        }
    }

    /// The run of [`after_final`] and [`after_short`]: end the answer, `cut` or not, and when it was
    /// the last, send what was held; whether the run comes again. One that comes again ended its answer already, and goes on with
    /// the frame it stopped at, though another answer began meanwhile: a link may have a part of it.
    fn run_after_final(&self, cut: bool) -> bool {
        let again = self.comes_again.swap(false, Ordering::Relaxed);
        if !again {
            self.count_answer_over(cut);
        }
        let comes = (again || self.releases()) && self.release_held(true);
        self.comes_again.store(comes, Ordering::Relaxed);
        comes
    }

    /// Whether the last answer is over and what it held is to go out.
    fn releases(&self) -> bool {
        locked(&self.cache)
            .as_ref()
            .is_some_and(|cache| cache.phase() == Phase::Releasing)
    }

    /// Send what was held, oldest first, until nothing is left. The cache's lock is let go for each
    /// put, so a send in between is held behind what is still waiting. One thread at a time sends:
    /// one that finds another at it, or itself at it inside one of its own puts, leaves the rest to
    /// it, which looks once more when it is through. `in_run` says the puts are a run's of a node that
    /// puts (`ZEXT_AFTER_ANSWER_PUTS`): `true` where a link had no room, the run then coming again.
    fn release_held(&self, in_run: bool) -> bool {
        let thread = wz_host_sync::current_thread();
        loop {
            if self.releasing.load(Ordering::Acquire) == thread {
                return false;
            }
            let Some(mut release) = self.release.try_lock() else {
                return false;
            };
            let comes = self.send_held(&mut release, in_run, thread);
            drop(release);
            if comes || !self.releases() {
                return comes;
            }
        }
    }

    /// Put the frame `release` waits with and then each held one, as [`Self::release_held`] says, by
    /// `thread`, the calling one. A frame no link takes is given up, and counted.
    fn send_held(&self, release: &mut Release<'_>, in_run: bool, thread: usize) -> bool {
        self.releasing.store(thread, Ordering::Release);
        let comes = loop {
            let next = release.pending.take().or_else(|| {
                let (len, kind) = locked(&self.cache).as_mut()?.next_held(release.room)?;
                Some(Pending {
                    len,
                    kind,
                    cut: None,
                })
            });
            let Some(Pending { len, kind, cut }) = next else {
                break false;
            };
            let Some(frame) = release.room.get(..len) else {
                break false;
            };
            match self.put(frame, cut, true) {
                // One a peer missed went out all the same, and its link counts it.
                Ok(_) => {}
                Err((ZEXT_ERR_BUSY, cut)) if in_run && !self.is_gone() => {
                    release.pending = Some(Pending { len, kind, cut });
                    break true;
                }
                Err(_) => {
                    if let Some(cache) = locked(&self.cache).as_mut() {
                        cache.give_up(kind);
                    }
                }
            }
        };
        self.releasing.store(0, Ordering::Release);
        comes
    }

    /// Let go of the cache, after which nothing of the program's storage is read or written. An
    /// answer whose final still waits for its link is ended here, and what it held is sent, since
    /// nothing sends it later, the frame that waits for a link first. The thread that sends what was
    /// held is waited for, unless it is this one, inside a put of its own, which reads nothing once
    /// that put returns. The thread that sends an answer is waited for the same way. The answers not
    /// sent whole are given up by who has the turn, or takes it once the session has room.
    fn finish(&self) {
        if let Some(cache) = locked(&self.cache).as_mut() {
            while cache.phase() == Phase::Serving {
                cache.end_answer();
            }
        }
        let thread = wz_host_sync::current_thread();
        if self.releasing.load(Ordering::Acquire) == thread {
            *locked(&self.cache) = None;
        } else {
            let mut release = locked(&self.release);
            self.send_held(&mut release, false, thread);
            *locked(&self.cache) = None;
        }
        if self.answering.load(Ordering::Acquire) != thread {
            drop(locked(&self.turn));
        }
    }

    /// Have the session run `node`, one of this state's, for `query`, with a share of the state its
    /// run lets go of.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn runs_after(
        self: &Arc<Self>,
        query: *const z_loaned_query_t,
        node: &UnsafeCell<zext_after_answer_t>,
    ) -> ZResult {
        let share = Arc::into_raw(Arc::clone(self));
        let code = zext_interface_after_answer(query, node.get());
        if code != Z_OK {
            // Refused: the share is this one's again.
            drop(Arc::from_raw(share));
        }
        code
    }

    /// End the answer to `query` as its requester is `told`: once its final has left, so what was held
    /// is on the link behind it and an answer cut meanwhile is counted, or at once where the session
    /// runs nothing after it. An answer given up is marked so before its query is let go of.
    ///
    /// # Safety
    /// As [`Self::runs_after`]'s.
    unsafe fn end(self: &Arc<Self>, query: *const z_loaned_query_t, told: Told) -> Settled {
        let whole = told.is_whole();
        let node = if whole { &self.after } else { &self.short };
        if self.runs_after(query, node) != Z_OK {
            self.end_answer(!whole);
        }
        Settled::ended(told)
    }

    /// Whether the program dropped the cache, after which nothing of its storage is read.
    fn is_gone(&self) -> bool {
        locked(&self.cache).is_none()
    }

    /// Send `frame` as the shape says, from `cut` on, each reply by `reply`.
    fn send_frame(
        &self,
        frame: &[u8],
        cut: Option<Cut>,
        reply: &dyn Fn(&[u8]) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        if self.shape == ReplayReplyShape::FramePerSample {
            return reply(frame);
        }
        let chunk = *locked(&self.chunk_bytes);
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

    /// Send `query` what `turn` has left to tell it: what it was told, or `None` where the session
    /// refused a reply, `turn` standing at that one.
    ///
    /// # Safety
    /// `query` is a live loaned query.
    unsafe fn send_rest(
        &self,
        turn: &mut Turn<'_>,
        query: *const z_loaned_query_t,
    ) -> Option<Told> {
        let keyexpr = z_query_keyexpr(query);
        let reply = |bytes: &[u8]| {
            let sent = with_payload(bytes, |payload| {
                z_query_reply(query, keyexpr, payload, core::ptr::null())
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
        while let Rest::Frames { listed, sent, cut } = turn.rest {
            if sent >= listed {
                return Told::whole(&turn.rest);
            }
            let went = if self.is_gone() {
                Err(Stop::Never)
            } else {
                self.send_frame(turn.area.frame(sent), cut, &reply)
            };
            match went {
                Ok(()) => {
                    turn.rest = Rest::Frames {
                        listed,
                        sent: sent.saturating_add(1),
                        cut: None,
                    }
                }
                Err(Stop::Refused(cut)) => {
                    turn.rest = Rest::Frames { listed, sent, cut };
                    return None;
                }
                Err(Stop::Never) => turn.rest = Rest::GivenUp,
            }
        }
        Some(Told::short())
    }

    /// Tell `query` the rest of its answer, having waited for room first where the session just
    /// `refused` a reply of it: what it was told, or `None` where the turn waits for room. An
    /// answer no room will come for is given up.
    ///
    /// # Safety
    /// As [`Self::runs_after`]'s; the caller has the turn, and leaves it to the run for `None`.
    unsafe fn tell(
        self: &Arc<Self>,
        turn: &mut Turn<'_>,
        query: *const z_loaned_query_t,
        refused: bool,
    ) -> Option<Told> {
        if !refused {
            if let Some(told) = self.send_rest(turn, query) {
                return Some(told);
            }
        }
        if self.runs_after(query, &self.room) == Z_OK {
            return None;
        }
        turn.rest = Rest::GivenUp;
        Some(Told::short())
    }

    /// Go on with the answers of the queries that are kept, the one under way and each that waits,
    /// until none is left or the session has no room. `refused` as [`Self::tell`]'s, for the first.
    ///
    /// # Safety
    /// The caller has the turn.
    unsafe fn go_on(self: &Arc<Self>, turn: &mut Turn<'_>, mut refused: bool) {
        loop {
            if turn.asked.is_none() {
                turn.asked = locked(&self.line).take_next();
                if turn.asked.is_none() {
                    return;
                }
                turn.begin(&self.cache);
            }
            let Some(query) = turn.asked.as_ref().map(Kept::loan) else {
                return;
            };
            let Some(told) = self.tell(turn, query, refused) else {
                return;
            };
            refused = false;
            let settled = self.end(query, told);
            if let Some(kept) = turn.asked.take() {
                kept.let_go(settled);
            }
        }
    }

    /// Run `f` with the turn, which the caller has.
    fn with_turn<R>(&self, f: impl FnOnce(&mut Turn<'static>) -> R) -> R {
        let mut turn = locked(&self.turn);
        self.answering
            .store(wz_host_sync::current_thread(), Ordering::Release);
        let done = f(&mut turn);
        self.answering.store(0, Ordering::Release);
        done
    }

    /// Answer `query` with an error alone.
    ///
    /// # Safety
    /// As [`Self::runs_after`]'s.
    unsafe fn refuse(self: &Arc<Self>, query: *const z_loaned_query_t) -> Settled {
        if let Some(cache) = locked(&self.cache).as_mut() {
            // An answer of no frame, which the end of this one ends.
            cache.begin_answer(&mut []);
        }
        self.end(query, Told::short())
    }

    /// Answer `query` with the snapshot of the rings, as the shape says: here as far as the session
    /// takes it, and the rest once it has room.
    ///
    /// # Safety
    /// `query` is the loaned query the queryable's callback was handed.
    unsafe fn answer(self: &Arc<Self>, query: *const z_loaned_query_t) -> Settled {
        let mut line = locked(&self.line);
        let refused = match line.line_up(|| Kept::of(query)) {
            AnswerPlace::Waits(kept) => return Settled::kept(kept),
            AnswerPlace::Refused => true,
            AnswerPlace::Turn => false,
        };
        drop(line);
        if refused {
            return self.refuse(query);
        }
        self.with_turn(|turn| {
            turn.begin(&self.cache);
            let (settled, refused) = match self.send_rest(turn, query) {
                Some(told) => (self.end(query, told), false),
                None => match Kept::of(query) {
                    Some(kept) => (Settled::kept(turn.asked.insert(kept)), true),
                    None => (self.end(query, Told::short()), false),
                },
            };
            self.go_on(turn, refused);
            settled
        })
    }
}

/// The queryable's callback: answer the query.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    // The closure's share, which its drop lets go of (`on_query_drop`).
    let shared = ManuallyDrop::new(Arc::from_raw(context.cast_const().cast::<Shared>()));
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

/// The run of the share `context` is, of an answer `cut` says was cut or not.
///
/// # Safety
/// `context` is a share of the state, left to this until its last run.
unsafe fn after_answer(context: *mut c_void, cut: fn(&Shared) -> bool) {
    let shared = ManuallyDrop::new(Arc::from_raw(context.cast_const().cast::<Shared>()));
    let comes = crate::ffi::catch(|| shared.run_after_final(cut(&shared)));
    // The share is the next run's where the session makes one.
    if !matches!(comes, Some(true)) {
        drop(ManuallyDrop::into_inner(shared));
    }
}

/// What the session runs once it has room to go on with the answer under way. `context` is a share
/// of the state, let go of here.
unsafe extern "C" fn after_room(context: *mut c_void) {
    let shared = Arc::from_raw(context.cast_const().cast::<Shared>());
    let _ = crate::ffi::catch(|| shared.with_turn(|turn| shared.go_on(turn, false)));
}

/// A node of the state for the session to run `run` by, once what it `awaits` has come.
fn node(run: unsafe extern "C" fn(*mut c_void), awaits: u32) -> UnsafeCell<zext_after_answer_t> {
    UnsafeCell::new(zext_after_answer_t {
        run: Some(run),
        context: core::ptr::null_mut(),
        reserved_next: core::ptr::null_mut(),
        reserved_waits: 0,
        awaits,
    })
}

/// The queryable's drop: release its share of the state.
unsafe extern "C" fn on_query_drop(context: *mut c_void) {
    drop(Arc::from_raw(context.cast_const().cast::<Shared>()));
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
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = 0;
        let shape = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape_of(&shape),
            Err(code) => return code,
        };
        if shape.depth == 0 || shape.instances == 0 || shape.frame_max == 0 {
            return Z_EINVAL;
        }
        match storage_bytes_of(&shape) {
            Some(bytes) => {
                *out = bytes;
                Z_OK
            }
            None => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    })
}

/// A replay cache of `shape` over the program's `storage`, made on `session` (whose policies and
/// `REPLAY_DEPTH_MAX` it reads, once) and putting the message on `publisher`. It records and
/// answers nothing until the program records a frame and serves.
///
/// `this_` holds the gravestone on every error. `refusal` may be null; when it is not, it holds the
/// gravestone on success and the reason on `_Z_ERR_CONFIG_INVALID_VALUE`.
///
/// Returns `Z_ERR_NULL` for a null `this_`, session, publisher, shape or storage;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `_Z_ERR_CONFIG_INVALID_VALUE` for a shape out of
/// range (a depth past the session's `REPLAY_DEPTH_MAX` among them) or storage shorter than
/// `zext_replay_publisher_storage_size`; `ZEXT_ERR_UNSUPPORTED` for a session whose replay
/// policy has a value this door does not know (a core of a later extension interface); `Z_OK`
/// otherwise.
///
/// # Safety
/// `this_` is writable; `session` and `publisher` are null or loans of this library, kept until
/// the cache is dropped; `storage` is writable for `storage_len` bytes, left to the cache until it
/// is dropped; `shape` is null or valid; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_new(
    this_: *mut zext_owned_replay_publisher_t,
    session: *const z_loaned_session_t,
    publisher: *const z_loaned_publisher_t,
    storage: *mut u8,
    storage_len: usize,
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
        let Some(mut storage) = Lent::new(storage.cast(), storage_len) else {
            return Z_ERR_NULL;
        };
        let facts = match session_facts(session) {
            Ok(facts) => facts,
            Err(code) => return code,
        };
        if facts.closed {
            return Z_ERR_SESSION_CLOSED;
        }
        let Some(policy) = ReplayPolicies::of(&facts) else {
            return ZEXT_ERR_UNSUPPORTED;
        };
        let shape = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape_of(&shape),
            Err(code) => return code,
        };
        let depth_max = quota_of_count(facts.replay_depth_max);
        // The rings' bytes, when the storage holds the rings and the answer's area.
        let fits = |rings: usize| {
            storage_bytes_of(&shape)
                .is_some_and(|total| total <= storage_len)
                .then_some(rings)
        };
        let rings = shape.storage_bytes().and_then(fits);
        let made = match rings.and_then(|rings| storage.split(rings)) {
            Some(rings) => {
                let rings = rings.into_bytes();
                ReplayPublisher::new(rings, shape, depth_max, policy.serve_holds_sends)
                    .map(|cache| (cache, storage))
            }
            // Storage short of the rings and the answer's area, or a shape whose size overflows:
            // the reason is the one the cache gives over no storage, which names a fault of the
            // shape first and writes nothing.
            _ => match ReplayPublisher::new(&mut [], shape, depth_max, policy.serve_holds_sends) {
                Err(why) => Err(why),
                Ok(_) => Err(CreateRefused::StorageShort),
            },
        };
        // The answer's area is what the shape's bytes left after the rings, so it holds one.
        let made = made.and_then(|(cache, answer)| {
            let (area, release) =
                AnswerArea::over(answer, &shape).ok_or(CreateRefused::StorageShort)?;
            Ok((cache, area, release))
        });
        let (cache, area, release) = match made {
            Ok(made) => made,
            Err(why) => {
                tell_refusal(refusal, create_text(why));
                return Z_ERR_CONFIG_INVALID_VALUE;
            }
        };
        let shared = Arc::new(Shared {
            cache: ThreadsMutex::for_threads(Some(cache)),
            segments: ThreadsMutex::for_threads(None),
            live_segments: ThreadsMutex::for_threads(None),
            chunk_bytes: ThreadsMutex::for_threads(0),
            shape: policy.reply_shape,
            line: ThreadsMutex::for_threads(AnswerLine::new()),
            turn: ThreadsMutex::for_threads(Turn {
                area,
                rest: Rest::GivenUp,
                asked: None,
            }),
            answering: AtomicUsize::new(0),
            release: ThreadsMutex::for_threads(Release {
                room: release,
                pending: None,
            }),
            releasing: AtomicUsize::new(0),
            comes_again: AtomicBool::new(false),
            // The loan's words, copied as a C program copies the struct its header declares.
            publisher: core::ptr::read(publisher),
            after: node(after_final, ZEXT_AFTER_ANSWER_OVER | ZEXT_AFTER_ANSWER_PUTS),
            short: node(
                after_short,
                ZEXT_AFTER_ANSWER_OVER_SHORT | ZEXT_AFTER_ANSWER_PUTS,
            ),
            room: node(after_room, ZEXT_AFTER_ANSWER_ROOM),
        });
        for node in [&shared.after, &shared.short, &shared.room] {
            (*node.get()).context = Arc::as_ptr(&shared).cast_mut().cast();
        }
        let handle = Box::new(Handle {
            shared,
            session: core::ptr::read(session),
            queryable: ThreadsMutex::for_threads(None),
        });
        (*this_).handle = Box::into_raw(handle).cast::<c_void>();
        Z_OK
    })
}

/// Record `frame`, sent at `time_ms` (the program's clock, which orders an answer) on instance
/// `instance`, without sending it: for a program that sends the frame itself.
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
        let mut cache = locked(&handle.shared.cache);
        let Some(cache) = cache.as_mut() else {
            return Z_ERR_NULL;
        };
        match cache.record(instance, time_ms, bytes_arg(frame, len)) {
            Ok(_) => Z_OK,
            Err(why) => record_code(why),
        }
    })
}

/// Record `frame`, sent at `time_ms` on instance `instance`, and put it on the cache's publisher,
/// or, while an answer is served under `replay-serve-holds-sends = on`, hold it: a
/// `ZEXT_REPLAY_SEND_PERIODIC` frame as its instance's latest, a `ZEXT_REPLAY_SEND_EVENT` one
/// in the queue. A held frame goes out once the final of the last answer has left, the final of a
/// query past the 32 a session waits for at once not waited for. `dispatch` may be null; it
/// receives a `ZEXT_REPLAY_SENT`, `_HELD`, `_HELD_REPLACED`, `_DEFERRED` or `_DEFERRED_OVERWROTE`
/// value.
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
        if !handle.shared.can_send() {
            return Z_EINVAL;
        }
        let frame = bytes_arg(frame, len);
        let decided = match locked(&handle.shared.cache).as_mut() {
            Some(cache) => cache.send(instance, time_ms, frame, kind),
            None => return Z_ERR_NULL,
        };
        let decided = match decided {
            Ok(decided) => decided,
            Err(why) => return record_code(why),
        };
        if !dispatch.is_null() {
            *dispatch = dispatch_code(decided);
        }
        match decided {
            Dispatch::Now => match handle.shared.put(frame, None, false) {
                Ok(code) | Err((code, _)) => code,
            },
            Dispatch::Held { .. } | Dispatch::Deferred { .. } => Z_OK,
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
/// the pieces of; under `frame-per-sample` it is not read and may be null.
///
/// `refusal` may be null; when it is not, it holds the gravestone on success and the reason on
/// `_Z_ERR_CONFIG_INVALID_VALUE`. Returns `Z_ERR_NULL` for a null cache, keyexpr or suffix, the
/// gravestone, or under `segmented` null options, profile or values; `ZEXT_ERR_UNSUPPORTED` under
/// `segmented` for a reserved byte of `options` set; `Z_EINVAL` for a suffix or
/// text that is not UTF-8, a cache that serves already, or a chunk size of 0 under `segmented`;
/// `Z_EINVAL` for a suffixed key that is not a key expression; `_Z_ERR_CONFIG_INVALID_VALUE`
/// for a segment profile or values refused; otherwise what `z_declare_queryable` answers.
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
        let served = format!("{key}{suffix}");
        // The key is made here, of the caller's key and suffix: a text no view holds is refused
        // before anything else is read.
        let mut view: z_view_keyexpr_t = core::mem::zeroed();
        let made =
            z_view_keyexpr_from_substr(&mut view, served.as_ptr().cast::<c_char>(), served.len());
        if made != Z_OK {
            return made;
        }
        let mut queryable = locked(&handle.queryable);
        if queryable.is_some() {
            return Z_EINVAL;
        }
        let shared = &handle.shared;
        if shared.shape == ReplayReplyShape::Segmented {
            let options = match crate::sized_in::read_in(options) {
                Ok(options) => options,
                Err(code) => return code,
            };
            if !options.reserved_zero() {
                return ZEXT_ERR_UNSUPPORTED;
            }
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
                    *locked(&shared.segments) = Some(answers);
                    *locked(&shared.live_segments) = Some(live);
                }
                (Err(why), _) | (_, Err(why)) => {
                    write_refusal(refusal, &why.to_string());
                    return Z_ERR_CONFIG_INVALID_VALUE;
                }
            }
            *locked(&shared.chunk_bytes) = options.chunk_bytes;
        }
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        // The closure door refuses only a null closure.
        z_closure_query(
            &mut closure,
            Some(on_query),
            Some(on_query_drop),
            Arc::into_raw(Arc::clone(shared))
                .cast_mut()
                .cast::<c_void>(),
        );
        let mut declared: z_owned_queryable_t = core::mem::zeroed();
        // The closure is consumed on every path: a refusal runs its drop, which lets go of the
        // share handed to it above.
        // A history cache's queryable: a row the session's open kept for caches where it kept any.
        let code = zext_interface_declare_history_queryable(
            &handle.session,
            &mut declared,
            z_view_keyexpr_loan(&view),
            z_closure_query_move(&mut closure),
            core::ptr::null(),
        );
        if code == Z_OK {
            *queryable = Some(declared);
        }
        code
    })
}

/// Where the cache stands: `ZEXT_REPLAY_SERVING_IDLE`, `_ANSWERING` or `_RELEASING`, or
/// `ZEXT_REPLAY_NO_CACHE` for a null cache or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned cache.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_publisher_get_phase(
    this_: *const zext_loaned_replay_publisher_t,
) -> zext_replay_phase_t {
    guard_val(|| {
        let Some(handle) = handle_of(this_) else {
            return ZEXT_REPLAY_NO_CACHE;
        };
        match locked(&handle.shared.cache).as_ref() {
            Some(cache) => phase_code(cache.phase()),
            None => ZEXT_REPLAY_NO_CACHE,
        }
    })
}

/// What the cache counted, written to `out`. `Z_ERR_NULL` for a null cache, the gravestone or a
/// null `out`; `Z_EINVAL` for a `struct_size` short of the struct, nothing written then.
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
    crate::abi::obj_drop(this_.cast(), <zext_owned_replay_publisher_t>::facts());
}

/// Let go of the cache a live handle holds: its queryable is undeclared, what it held is sent, and
/// an answer still in progress finds no cache.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_replay_publisher(handle: *mut c_void) {
    let handle = Box::from_raw(handle.cast::<Handle>());
    if let Some(mut queryable) = locked(&handle.queryable).take() {
        z_undeclare_queryable(z_queryable_move(&mut queryable));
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

#[cfg(test)]
mod tests {

    /// Every reserved byte this target has is seen set, and the defaults' as zero, so the serving
    /// door refuses options with one set. Turned red by a check that leaves `reserved_size` or
    /// `reserved_tail` unread.
    #[test]
    fn a_reserved_byte_set_is_seen() {
        let defaults = zext_replay_serve_options_t::default();
        assert!(defaults.reserved_zero());
        for at in 0..defaults.reserved_size.len() + defaults.reserved_tail.len() {
            let mut set = defaults;
            if let Some(byte) = set.reserved_size.get_mut(at) {
                *byte = 1;
            } else {
                set.reserved_tail[at - defaults.reserved_size.len()] = 1;
            }
            assert!(!set.reserved_zero(), "byte {at}");
        }
    }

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
        crate::sized_in::the_size_rule_holds(&zext_replay_serve_options_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
        });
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
    use alloc::vec::Vec;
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

    /// An answer is told whole once its every frame went, and an empty one at once. Turned red by one
    /// told whole with a frame left, by a frame in pieces counted before its last, or by an answer
    /// given up told whole.
    #[test]
    fn an_answer_is_whole_once_every_frame_went() {
        let rest = |sent, cut| Rest::Frames {
            listed: 2,
            sent,
            cut,
        };
        let cut = Some(Cut {
            transfer: 1,
            sent: 3,
        });
        for unfinished in [rest(0, None), rest(1, None), rest(1, cut), Rest::GivenUp] {
            assert!(Told::whole(&unfinished).is_none(), "{unfinished:?}");
        }
        for whole in [
            rest(2, None),
            Rest::Frames {
                listed: 0,
                sent: 0,
                cut: None,
            },
        ] {
            assert!(Told::whole(&whole).is_some_and(|told| told.is_whole()));
        }
        assert!(!Told::short().is_whole());
    }

    /// An answer is copied into the area past the rings, in the cache's order, and nowhere else:
    /// every copy and the release's room lie in the program's storage, aligned wherever that
    /// storage starts. Turned red by an answer copied anywhere but the program's storage.
    #[test]
    fn an_answer_is_copied_into_the_programs_storage_in_order() {
        let shape = Shape {
            depth: 2,
            instances: 2,
            frame_max: 8,
        };
        let rings = shape.storage_bytes().expect("a shape that fits");
        let total = storage_bytes_of(&shape).expect("a shape that fits");
        let mut storage = alloc::vec![0xAA_u8; total + align_of::<usize>()];
        let recorded: [(usize, &[u8]); 3] = [(1, b"one"), (0, b"two"), (1, b"three")];
        let expected: [&[u8]; 3] = [b"one", b"two", b"three"];
        for offset in 0..align_of::<usize>() {
            let program = &mut storage[offset..offset + total];
            let span = program.as_ptr_range();
            let (ring_bytes, answer_bytes) = program.split_at_mut(rings);
            let mut cache = ReplayPublisher::new(ring_bytes, shape, Quota::at_most(2), false)
                .expect("a cache over its rings");
            for (time, (instance, frame)) in recorded.iter().enumerate() {
                cache
                    .record(*instance, time as u64, frame)
                    .expect("recorded");
            }
            // SAFETY: the bytes are the test's, which reads them through the area alone.
            let lent = unsafe { Lent::new(answer_bytes.as_mut_ptr().cast(), answer_bytes.len()) };
            let (mut area, release) =
                AnswerArea::over(lent.expect("not null"), &shape).expect("an area over its bytes");
            assert_eq!(area.snapshot(&mut cache), 3, "offset {offset}");
            let copies: Vec<&[u8]> = (0..3).map(|slot| area.frame(slot)).collect();
            assert_eq!(copies, expected, "offset {offset}");
            for copy in &copies {
                assert!(
                    span.contains(&copy.as_ptr()),
                    "offset {offset}: a copy outside the program's storage"
                );
            }
            assert_eq!(release.len(), shape.frame_max);
            assert!(span.contains(&release.as_ptr()));
        }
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

    /// The storage a cache takes is the model's rings and the answer's area past them. Turned red
    /// by a size that leaves the area out.
    #[test]
    fn the_storage_size_is_the_rings_and_the_answers_area_and_zero_for_a_shape_refused() {
        let shape = zext_replay_shape_t {
            struct_size: core::mem::size_of::<zext_replay_shape_t>(),
            frame_max: 12,
            depth: 3,
            instances: 2,
        };
        let model = shape_of(&shape);
        // Two words of each of the six cells, six copies and one frame's room, and the slack.
        assert_eq!(
            AnswerArea::bytes(&model),
            Some(12 * size_of::<usize>() + 7 * 12 + align_of::<usize>() - 1)
        );
        let mut out = usize::MAX;
        // SAFETY: a local shape and out, and null ones.
        unsafe {
            assert_eq!(zext_replay_publisher_storage_size(&shape, &mut out), Z_OK);
            assert_eq!(
                out,
                model.storage_bytes().unwrap() + AnswerArea::bytes(&model).unwrap()
            );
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
                zext_replay_publisher_new(
                    &mut this,
                    core::ptr::null(),
                    core::ptr::null(),
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape,
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL
            );
            assert!(!zext_internal_replay_publisher_check(&this));
            assert_eq!(
                zext_replay_publisher_get_phase(zext_replay_publisher_loan(&this)),
                ZEXT_REPLAY_NO_CACHE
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
