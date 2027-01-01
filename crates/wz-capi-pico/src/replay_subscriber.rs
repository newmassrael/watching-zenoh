// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_replay_subscriber_*`: the replay cache of a subscriber, from C. It subscribes to a
//! message's key, watches the session's peers for the message's replay queryable (the key plus
//! the suffix the program states), asks each publisher as it appears for what it last sent, and
//! hands the program every sample, replies and live samples alike, judged by one receiving judge,
//! with a flag that says which it is.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `replay-cache` capability implies `unstable-api`. The round, the
//! table of publishers and the held live samples are [`wz_session_core::replay_subscriber`]'s,
//! the admission of a reply to the judge is [`wz_app_frame::replay_admission`]'s, and the judge
//! is the program's own receiver ([`wz_app_frame::e2e_receiver`]), which the subscriber takes.
//! This file is the pico ABI's names, result codes, callbacks and ownership around them.
//!
//! # Asking
//!
//! A publisher appears when the declaration watch tells a queryable declared on exactly the
//! suffixed key, by a node it names. It is asked each time it appears, by a get on the suffixed
//! key: addressed to that node when the session's `targeted-query` policy admits it, otherwise
//! asked of every node that answers the key, whose replies the judge has passed are dropped as
//! duplicates or stale. One whose link was lost appears again as the link comes back, and is asked
//! again for what it sent meanwhile. The watch hears no member of a multicast group, so no get is
//! made for a publisher that only a group reaches; nothing says so here, where a live sample that
//! names no node may be the session's own. Each link is told the subscriber's own declaration before the
//! get goes over it ([`zext_interface_tell_subscriber_first`]), whatever pace the session tells
//! its declarations at: what the publisher sends after it answered comes over a link that knows the
//! subscriber, so nothing falls between the replies and the live samples. A get asks for every
//! reply, unconsolidated, and ends at the latest after the round deadline. A publisher whose
//! queryable a link already held when the subscriber was made appears all the same: the declaration
//! watch tells what each peer holds first, so the subscriber may be made before or after the links
//! to its publishers come up. A watch that says it lost declarations is declared again for the same
//! reason (`Shared::watch_again`): what each peer holds is told from the start, a publisher the
//! table holds under the declaration told is not asked again. One that says as its catch-up ends that
//! the session's tables miss what a peer declared is not: a watch declared again would be told the
//! same, and the count tells the program.
//!
//! # Order
//!
//! Under the session's `replay-live-before-answer = hold-back` the live samples that arrive before
//! the first round is over are held in the program's store and handed on after its last reply;
//! under `deliver` they are handed on as they arrive. A reply of an abandoned round is dropped.
//! Under `replay-reply-shape = segmented` every payload, live or replied, is one piece of a frame
//! of the segment profile the options name: the pieces are joined first
//! ([`wz_app_frame::replay_pieces`]), the replies of each query apart from the live ones and from
//! each other's, and only a joined frame is admitted, judged and handed on. A frame with a piece
//! missing is given up, and counted, and the frames around it are not.
//!
//! # Time
//!
//! Milliseconds in 32 bits that wrap, derived from the program's time base given in the options,
//! which the subscriber holds while it lives, or the library's monotonic clock from the creation
//! when it gives none (`crate::door_reads::Clock`). The deadlines are judged by
//! `zext_replay_subscriber_poll`, which the program calls on its own cadence; the judge is
//! handed the same reading as the time a sample arrived.
//!
//! # Threads
//!
//! The callbacks the session hands samples, replies and declarations to take the subscriber's
//! lock, and the program's closure runs inside it, on that thread or on the one that polls, so it
//! is called for one sample at a time in the order the judge saw them, and must not call a door of
//! its own subscriber. The sample and the frame it points to are valid only for the call.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::alloc::Layout;
use core::ffi::{c_char, c_void};
use core::mem::ManuallyDrop;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use wz_app_frame::e2e_receiver::Receiver;
use wz_app_frame::replay_admission::{admit, Admission};
use wz_app_frame::replay_pieces::{Joined, PieceJoiner};
use wz_heap::kept::Shared as Counted;
use wz_heap::{heap_box, write_fields};
use wz_session_core::limit_binding::Quota;
use wz_session_core::policy::ReplayReplyShape;
use wz_session_core::replay_subscriber::{
    held_bytes, CreateRefused, Deadlines, LiveFate, Phase, PublisherSlot, ReplaySubscriber,
    ReplyFate,
};
use wz_session_core::session_zid::ZID_MAX;
use wz_session_core::try_sentence;

use crate::abi::{z_loaned_bytes_t, z_loaned_keyexpr_t, z_view_keyexpr_t};
use crate::cancellation::{
    z_cancellation_token_cancel, z_cancellation_token_clone, z_cancellation_token_drop,
    z_cancellation_token_loan, z_cancellation_token_move, z_moved_cancellation_token_t,
    z_owned_cancellation_token_t,
};
use crate::closures::{
    zext_closure_replay_sample_call, zext_closure_replay_sample_drop,
    zext_closure_replay_sample_loan, zext_closure_replay_sample_move,
    zext_internal_closure_replay_sample_check, zext_internal_closure_replay_sample_null,
    zext_loaned_closure_replay_sample_t, zext_moved_closure_replay_sample_t,
    zext_owned_closure_replay_sample_t,
};
use crate::decl_watch::{
    zext_closure_declaration_event, zext_closure_declaration_event_move, zext_declaration_event_t,
    zext_declare_declaration_listener, zext_moved_declaration_listener_t,
    zext_owned_closure_declaration_event_t, zext_owned_declaration_listener_t,
    zext_undeclare_declaration_listener, ZEXT_DECLARATION_DECLARED, ZEXT_DECLARATION_LOST,
    ZEXT_DECLARATION_PHASE_INITIAL, ZEXT_DECLARATION_UNDECLARED, ZEXT_ENTITY_QUERYABLE,
};
use crate::door_reads::{Clock, TimeBaseLoan};
use crate::e2e::{
    bytes_arg, keyexpr_text, locked, replay_facts, session_facts, share_of, share_out, unlocked,
    utf8_arg, ThreadsMutex,
};
use crate::e2e_receiver::{take_boxed_receiver, zext_moved_e2e_receiver_t};
use crate::e2e_verdict::{to_c, zext_e2e_verdict_t};
use crate::ext_interface::{
    zext_interface_bytes_view, zext_interface_cancellation_token_new,
    zext_interface_run_in_callback, zext_interface_tell_subscriber_first,
};
use crate::ffi::{catch, guard_val, guarded, size_into};
use crate::get::{
    z_closure_reply, z_closure_reply_move, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_owned_closure_reply_t, z_reply_is_ok, z_reply_ok,
    Z_CONSOLIDATION_MODE_NONE, Z_QUERY_TARGET_ALL,
};
use crate::get_end::{
    zext_get, zext_get_end_t, zext_get_options_default, zext_get_options_t, ZEXT_GET_ANSWERED,
    ZEXT_GET_TIMED_OUT,
};
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::lent::Lent;
use crate::option_defaults::{defaults, preset, write_defaults, Defaults};
use crate::pubsub::{
    z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
    z_loaned_subscriber_t, z_owned_closure_sample_t, z_owned_subscriber_t, z_sample_payload,
    z_subscriber_loan, z_subscriber_move, z_undeclare_subscriber,
};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::session::z_loaned_session_t;
use crate::sized::Out;
use crate::zid::{z_id_t, Z_ID_SIZE};

// The peer a get is addressed to is the zenoh id the watch named, in the layout of `z_id_t`.
const _: () = assert!(Z_ID_SIZE == ZID_MAX);

/// Where a subscriber's round stands.
pub type zext_replay_round_phase_t = u8;
/// No publisher has appeared yet.
pub const ZEXT_REPLAY_ROUND_IDLE: zext_replay_round_phase_t = 0;
/// A round's queries are out and no reply has come yet.
pub const ZEXT_REPLAY_ROUND_ASKING: zext_replay_round_phase_t = 1;
/// At least one reply of the round came.
pub const ZEXT_REPLAY_ROUND_ANSWERING: zext_replay_round_phase_t = 2;
/// A deadline passed, or the held samples filled their store, before the round was over, or a query of
/// it was answered with an error.
pub const ZEXT_REPLAY_ROUND_ABANDONED: zext_replay_round_phase_t = 3;
/// The round is over, or no publisher appeared before the round deadline.
pub const ZEXT_REPLAY_ROUND_LIVE: zext_replay_round_phase_t = 4;

/// One sample handed to the program: 56 bytes on a 64-bit target. `struct_size` states the bytes
/// the library filled, so a program built against a later struct reads a field only when it lies
/// under it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_replay_sample_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// The frame as it arrived, valid only for the call.
    pub frame: *const u8,
    /// Its length.
    pub len: usize,
    /// The judge's verdict, valid only for the call and never null; zero but its `struct_size` when
    /// `judged` is false. Pointed at, so a member it grows by moves none of this struct's.
    pub verdict: *const zext_e2e_verdict_t,
    /// The node a reply came from, all zero where it is not known, as for a live sample.
    pub node: z_id_t,
    /// True for a reply of a replay, false for a live sample.
    pub from_replay: bool,
    /// True when the judge judged it; false when the stream the subscriber was made with is not
    /// one the receiver judges in.
    pub judged: bool,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 2],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_replay_sample_t, frame) == WORD);
    assert!(offset_of!(zext_replay_sample_t, len) == 2 * WORD);
    assert!(offset_of!(zext_replay_sample_t, verdict) == 3 * WORD);
    assert!(offset_of!(zext_replay_sample_t, node) == 4 * WORD);
    assert!(offset_of!(zext_replay_sample_t, from_replay) == 16 + 4 * WORD);
    assert!(offset_of!(zext_replay_sample_t, judged) == 17 + 4 * WORD);
    assert!(offset_of!(zext_replay_sample_t, reserved) == 18 + 4 * WORD);
    assert!(size_of::<zext_replay_sample_t>() == 16 + 5 * WORD);
};

// The size and alignment the core states for the doors' library, whose view holds a sample as
// storage of that size: a sample of another layout fails here, in either library's build.
const _: () = assert!(
    core::mem::size_of::<zext_replay_sample_t>() == crate::closures::REPLAY_SAMPLE_BYTES
        && core::mem::align_of::<zext_replay_sample_t>() == crate::closures::REPLAY_SAMPLE_ALIGN
);

/// How a subscriber is made.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_replay_subscriber_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// How many publishers the storage has a row for; at least one.
    pub slot_count: usize,
    /// How many live samples the storage keeps before the first round is over, under `hold-back`,
    /// where 0 is refused. Under `deliver` none is kept, and 0 is what takes no storage.
    pub held_count: usize,
    /// The longest live sample kept so.
    pub held_cell: usize,
    /// The depth of the publishers' rings: a reply behind the judge's baseline by less is stale.
    pub depth: usize,
    /// The most queries in flight at once, 0 for no bound of the program's own; never above the
    /// querier's own bound, `QUERIER_MAX_PENDING_QUERIES` (itself 0 for none, upstream's).
    pub max_in_flight: usize,
    /// The receiver's stream every sample is judged in (0 under sender keying).
    pub stream: usize,
    /// The program's time base, which the subscriber holds while it lives, or null for the
    /// library's monotonic clock.
    pub time_base: TimeBaseLoan,
    /// Under `replay-reply-shape = segmented`, the segment profile the pieces are cut by
    /// (NUL-terminated JSON, BORROWED for the call); not read under `frame-per-sample`.
    pub segment_profile: *const c_char,
    /// How long a round waits for its next reply, and how long it lasts at most, in
    /// milliseconds; each 1 to 2147483647. No default: they are the deployment's.
    pub progress_ms: u32,
    pub round_ms: u32,
}

// The C header's layout, with no padding, on every target: a word of W bytes after the size.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_replay_subscriber_options_t, slot_count) == WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, held_count) == 2 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, held_cell) == 3 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, depth) == 4 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, max_in_flight) == 5 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, stream) == 6 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, time_base) == 7 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, segment_profile) == 8 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, progress_ms) == 9 * WORD);
    assert!(offset_of!(zext_replay_subscriber_options_t, round_ms) == 4 + 9 * WORD);
    assert!(size_of::<zext_replay_subscriber_options_t>() == 8 + 9 * WORD);
};

impl Default for zext_replay_subscriber_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            slot_count: 0,
            held_count: 0,
            held_cell: 0,
            depth: 1,
            max_in_flight: 0,
            stream: 0,
            progress_ms: 0,
            round_ms: 0,
            time_base: core::ptr::null(),
            segment_profile: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct (no row, no
// time base), which the door refuses or reads as it reads a program's.
crate::sized_in::sized_in!(unsafe zext_replay_subscriber_options_t);

/// What a subscriber counted, written into a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_replay_subscriber_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target, so the fields after it lie at one offset
    /// on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// Replies of an abandoned round's query, neither judged nor handed on.
    pub late_replies: u64,
    /// Replies of no query in flight, dropped.
    pub unknown_replies: u64,
    /// Replies of the frame the judge holds as its baseline, dropped.
    pub duplicates: u64,
    /// Replies behind the judge's baseline by less than the depth, dropped.
    pub stale: u64,
    /// Live samples held back.
    pub held: u64,
    /// Publishers not taken because every row was in use.
    pub table_full: u64,
    /// Rounds abandoned: the sum of the four counts after it.
    pub abandoned: u64,
    /// Of `abandoned`, the rounds no reply came to within the progress deadline. Since revision
    /// @abi-revision(replay-abandoned-by-cause), as the three after it.
    pub abandoned_no_progress: u64,
    /// Of `abandoned`, the rounds that lasted the round deadline, replies coming all the while.
    pub abandoned_round_time: u64,
    /// Of `abandoned`, the rounds a live sample came to that the store of held samples had no room for.
    pub abandoned_hold_full: u64,
    /// Of `abandoned`, the rounds whose queries all ended, one of them answered with an error, refused
    /// by the session (which had no room for it, among others), or ended by the session's close.
    pub abandoned_query_failed: u64,
    /// Under `segmented`, frames given up with a piece missing.
    pub frames_given_up: u64,
    /// Under `segmented`, payloads that joined nothing: not a piece, a wrong CRC, no place.
    pub unjoined_pieces: u64,
    /// Declarations of the publishers' queryables the session's watch lost
    /// (`ZEXT_DECLARATION_LOST`): when not zero, the rounds may miss a publisher that appeared, or
    /// wait on one that went, until the peers' declarations were read from the start again, which the
    /// subscriber does by itself as it hears of the loss, or at a later event or
    /// `zext_replay_subscriber_poll` where the session holds as many listeners as it admits. At least
    /// how many peers declared one the session had no room for, whose publishers the rounds miss as
    /// long as those links last. Since revision @abi-revision(replay-declarations-lost).
    pub declarations_lost: u64,
}

// The C header's layout, with no padding, on every target: `reserved_size` fills the size's 8 bytes
// where a word is 4, so each count lies at one offset on both widths.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_replay_subscriber_counts_t, late_replies) == 8);
    assert!(offset_of!(zext_replay_subscriber_counts_t, unknown_replies) == 16);
    assert!(offset_of!(zext_replay_subscriber_counts_t, duplicates) == 24);
    assert!(offset_of!(zext_replay_subscriber_counts_t, stale) == 32);
    assert!(offset_of!(zext_replay_subscriber_counts_t, held) == 40);
    assert!(offset_of!(zext_replay_subscriber_counts_t, table_full) == 48);
    assert!(offset_of!(zext_replay_subscriber_counts_t, abandoned) == 56);
    assert!(offset_of!(zext_replay_subscriber_counts_t, abandoned_no_progress) == 64);
    assert!(offset_of!(zext_replay_subscriber_counts_t, abandoned_round_time) == 72);
    assert!(offset_of!(zext_replay_subscriber_counts_t, abandoned_hold_full) == 80);
    assert!(offset_of!(zext_replay_subscriber_counts_t, abandoned_query_failed) == 88);
    assert!(offset_of!(zext_replay_subscriber_counts_t, frames_given_up) == 96);
    assert!(offset_of!(zext_replay_subscriber_counts_t, unjoined_pieces) == 104);
    assert!(offset_of!(zext_replay_subscriber_counts_t, declarations_lost) == 112);
    assert!(size_of::<zext_replay_subscriber_counts_t>() == 120);
};

impl Default for zext_replay_subscriber_counts_t {
    /// Nothing counted, in a struct of this build's size.
    fn default() -> Self {
        Self {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: core::mem::size_of::<Self>(),
            late_replies: 0,
            unknown_replies: 0,
            duplicates: 0,
            stale: 0,
            held: 0,
            table_full: 0,
            abandoned: 0,
            abandoned_no_progress: 0,
            abandoned_round_time: 0,
            abandoned_hold_full: 0,
            abandoned_query_failed: 0,
            frames_given_up: 0,
            unjoined_pieces: 0,
            declarations_lost: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first. The whole struct: a shorter one is of a program that
// reads other counts where the causes lie.
crate::sized::sized_out!(unsafe zext_replay_subscriber_counts_t);

/// An owned subscriber: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_replay_subscriber_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned subscriber: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_replay_subscriber_t {
    pub(crate) handle: *mut c_void,
}

/// A moved subscriber (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_replay_subscriber_t {
    pub(crate) _this: zext_owned_replay_subscriber_t,
}

impl zext_owned_replay_subscriber_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }
}

/// The counts the door keeps beside the round's.
#[derive(Default)]
struct Dropped {
    duplicates: u64,
    stale: u64,
    /// What the watch told it lost (`zext_replay_subscriber_counts_t::declarations_lost`).
    declarations_lost: u64,
}

struct State {
    /// The round over the program's storage; `None` once the program dropped the subscriber, so
    /// a callback that comes after reads nothing of the storage and hands nothing on.
    round: Option<ReplaySubscriber<'static>>,
    outlet: Outlet,
    depth: usize,
    clock: Clock,
    dropped: Dropped,
    /// Under `segmented`, the joining of the pieces; `None` under `frame-per-sample`.
    joiner: Option<PieceJoiner>,
}

/// What a sample goes through to the program: apart from the round, whose store a sample may be handed
/// on from.
struct Outlet {
    receiver: Receiver,
    stream: usize,
    /// The program's closure, dropped with the last share of [`Shared`]: its drop says that the
    /// program's storage is its own again.
    callback: SampleClosure,
}

/// A publisher to ask: its row, and its zenoh id padded as `z_id_t` lays it out.
struct Ask {
    slot: usize,
    zid: [u8; ZID_MAX],
}

/// What the session's callbacks and the doors share.
struct Shared {
    state: ThreadsMutex<State>,
    /// The session the subscriber was made on, as its loan reads.
    session: z_loaned_session_t,
    /// The key the publishers' replay queryables are declared on: the key and the suffix.
    replay_key: String,
    /// How long a get lives at most: the round deadline.
    get_timeout_ms: u64,
    /// The subscriber's loan, which each link is told before a publisher is asked: `None` until it
    /// is declared, and from before it is undeclared, so no ask reads a loan that went.
    told_first: ThreadsMutex<Option<z_loaned_subscriber_t>>,
    /// The declaration watch. Taken by who declares it, and only tried for from inside its calls:
    /// a declaration tells it what the peers hold before it returns.
    watch: ThreadsMutex<Watch>,
    /// How many times a watch told of a loss, wrapping.
    losses: AtomicU32,
    /// The session had no room for a query: read by the making of the subscriber, which answers for the
    /// ones asked before it returns.
    no_room: AtomicBool,
    /// What every query is asked under, which ends them all as the subscriber goes.
    queries: QueriesToken,
    places: RowQueries,
}

/// A cancellation token of the subscriber's own, none of those the program states for itself: reached
/// through the core's C doors alone, so the library that holds the subscriber's doors apart from the core
/// ends its queries as the one library does.
struct QueriesToken(z_owned_cancellation_token_t);

// SAFETY: the handle is a count of a token the core shares, read through the core's doors, which any
// thread may call.
unsafe impl Send for QueriesToken {}
// SAFETY: as `Send`; the handle itself is written as it is made and as it goes, and at no other time.
unsafe impl Sync for QueriesToken {}

impl QueriesToken {
    /// One no get is asked under yet, or `None` where the heap has no room for it.
    fn new() -> Option<Self> {
        // SAFETY: two pointers, null as the core's null token holds them.
        let mut token: z_owned_cancellation_token_t = unsafe { core::mem::zeroed() };
        // SAFETY: a local the core writes.
        let made =
            unsafe { crate::ffi::step(|| zext_interface_cancellation_token_new(&mut token)) };
        (made == Z_OK).then(|| Self(token))
    }

    /// `ask`, handed a moved token for the get it asks, which takes it.
    fn with<R>(&self, ask: impl FnOnce(*mut z_moved_cancellation_token_t) -> R) -> R {
        // SAFETY: as in `Self::new`; the token this holds is live, and the clone is a local until `ask`
        // moves it on.
        unsafe {
            let mut clone: z_owned_cancellation_token_t = core::mem::zeroed();
            crate::ffi::aside(|| {
                z_cancellation_token_clone(&mut clone, z_cancellation_token_loan(&self.0))
            });
            ask(z_cancellation_token_move(&mut clone))
        }
    }

    /// End every get asked under the token, and refuse each asked after. Waits for no callback of
    /// theirs, as a cancel made in a callback does: the subscriber may be let go of under a lock of the
    /// program's that one of them takes, and one that runs ends its get as it returns.
    fn cancel(&self) {
        unsafe extern "C" fn cancel(token: *mut c_void) {
            crate::ffi::aside(|| z_cancellation_token_cancel(token.cast()));
        }
        // SAFETY: the token this holds, live for the call; the cancel reads the handle and writes none.
        unsafe {
            let token = z_cancellation_token_loan(&self.0).cast_mut();
            crate::ffi::aside(|| zext_interface_run_in_callback(Some(cancel), token.cast()));
        }
    }
}

impl Drop for QueriesToken {
    fn drop(&mut self) {
        // SAFETY: the token made with this, let go of once.
        unsafe { z_cancellation_token_drop(z_cancellation_token_move(&mut self.0)) };
    }
}

/// The place of each row's query, made with the subscriber in the program's storage, so asking takes no
/// memory for it. A callback of a query reads its place without the lock, and one under way as the
/// subscriber is dropped does so after the drop returned: each holds a share of [`Shared`], and the
/// program's closure, whose drop says that the storage is its own again, goes with the last share.
///
/// A pointer and no reference: the closure's drop, which may release the storage, runs while [`Shared`]
/// is dropped.
struct RowQueries(NonNull<[RowQuery]>);

impl RowQueries {
    /// The places.
    ///
    /// # Safety of the read
    /// Whoever reads them holds a share of [`Shared`], so the program's closure has not been dropped
    /// and the storage is the subscriber's yet.
    fn all(&self) -> &[RowQuery] {
        // SAFETY: carved from the program's storage, which stands until the closure's drop ran.
        unsafe { self.0.as_ref() }
    }
}

/// The place of one row's query, the context of its get's reply closure. A row has one query in flight at
/// most: its publisher is asked again only once the one before ended.
struct RowQuery {
    /// The share of [`Shared`], which holds this place, that the get in flight holds; null for none.
    share: AtomicPtr<c_void>,
    /// The row.
    slot: usize,
    /// The call that asks is under way: a query that ends within it is gone on from by that call
    /// ([`ask`]) and not further up its own stack.
    calling: AtomicBool,
}

/// The declaration watch of a subscriber.
struct Watch {
    listener: zext_owned_declaration_listener_t,
    /// The count of [`Shared::losses`] as this watch was declared: what was lost before, it told of.
    knows: u32,
    /// The subscriber was dropped: no watch is declared from here.
    over: bool,
}

// SAFETY: the session's words are the handle of a session the program keeps open while the
// subscriber lives, and the doors called through them are pico's, which any thread may call, as the
// door the subscriber's loan is handed is; the rest is behind a lock, and the program's closure and
// time base are handed over for exactly that.
unsafe impl Send for Shared {}
// SAFETY: as for `Send`: nothing but the session's words, the key and the timeout, which no door
// writes, and an atomic count is read without a lock.
unsafe impl Sync for Shared {}

/// Behind a handle: the shared state and the subscriber.
struct Handle {
    shared: Counted<Shared>,
    subscriber: z_owned_subscriber_t,
}

/// The program's sample closure, held while the subscriber lives: its drop runs once, when the
/// subscriber goes or a refusal lets it go.
struct SampleClosure(zext_owned_closure_replay_sample_t);

impl SampleClosure {
    /// Take the program's moved closure and leave it null: `None` for a null pointer or a closure
    /// of no call, whose drop, when it has one, has run by then.
    ///
    /// # Safety
    /// `moved` is null or a moved closure of the program's.
    unsafe fn take(moved: *mut zext_moved_closure_replay_sample_t) -> Option<Self> {
        if moved.is_null() {
            return None;
        }
        let taken = Self(core::ptr::addr_of!((*moved)._this).read());
        zext_internal_closure_replay_sample_null(core::ptr::addr_of_mut!((*moved)._this));
        zext_internal_closure_replay_sample_check(&taken.0).then_some(taken)
    }
}

impl Drop for SampleClosure {
    fn drop(&mut self) {
        // SAFETY: the closure this subscriber holds, ended once.
        unsafe { zext_closure_replay_sample_drop(zext_closure_replay_sample_move(&mut self.0)) };
    }
}

/// One sample on its way to the program's closure.
struct Handing<'a> {
    callback: *const zext_loaned_closure_replay_sample_t,
    sample: &'a zext_replay_sample_t,
}

/// Hand a sample to the program's closure; the extension interface runs it.
///
/// # Safety
/// `handing` points at a live `Handing`.
unsafe extern "C" fn hand_over(handing: *mut c_void) {
    let handing = &*handing.cast_const().cast::<Handing<'_>>();
    let event = core::ptr::from_ref(handing.sample).cast();
    // SAFETY: the program's closure, called as its declaration says, with a sample that
    // outlives the call.
    let _ = catch(|| zext_closure_replay_sample_call(handing.callback, event));
}

/// The bytes of a payload the session hands over, in place, for the call; `None` for no payload.
///
/// # Safety
/// `payload` is null or a loaned payload of this library.
unsafe fn payload_bytes<'a>(payload: *const z_loaned_bytes_t) -> Option<&'a [u8]> {
    let mut data = core::ptr::null();
    let mut len = 0usize;
    if crate::ffi::aside(|| zext_interface_bytes_view(payload, &mut data, &mut len)) != Z_OK {
        return None;
    }
    Some(bytes_arg(data, len))
}

impl Outlet {
    /// Judge `frame` and hand it to the program: a reply when `from` names its publisher.
    // One body for a live sample, a reply and a held sample: each site inlined the verdict and the sample
    // written for the program over again.
    #[inline(never)]
    fn hand_on(&mut self, frame: &[u8], from: Option<[u8; ZID_MAX]>, now: Option<u32>) {
        // SAFETY: a loan of the closure this subscriber holds, a cast.
        let callback = unsafe { zext_closure_replay_sample_loan(&self.callback.0) };
        let now_ms = u64::from(now.unwrap_or(0));
        let (verdict, judged) = match self.receiver.receive(self.stream, frame, now_ms) {
            Ok(verdict) => (to_c(&verdict), true),
            Err(_) => (zext_e2e_verdict_t::default(), false),
        };
        let sample = zext_replay_sample_t {
            struct_size: core::mem::size_of::<zext_replay_sample_t>(),
            frame: frame.as_ptr(),
            len: frame.len(),
            verdict: &verdict,
            from_replay: from.is_some(),
            judged,
            node: z_id_t {
                id: from.unwrap_or([0; ZID_MAX]),
            },
            reserved: [0; core::mem::size_of::<usize>() - 2],
        };
        let handing = Handing {
            callback,
            sample: &sample,
        };
        // The program's callback runs as one of the core's, so a door of the core it calls does
        // not wait for the callback that is calling it.
        // SAFETY: `hand_over` reads the handing only during the call, which it outlives.
        unsafe {
            crate::ffi::aside(|| {
                zext_interface_run_in_callback(
                    Some(hand_over),
                    core::ptr::addr_of!(handing).cast_mut().cast::<c_void>(),
                )
            });
        }
    }
}

impl State {
    /// Hand on, in arrival order, every held sample the round has released, each from the program's
    /// storage it lies in.
    #[inline(never)]
    fn release(&mut self, now: Option<u32>) {
        let Some(round) = self.round.as_mut() else {
            return;
        };
        while let Some(sample) = round.pop_released() {
            self.outlet.hand_on(sample, None, now);
        }
    }

    /// The zenoh id of the publisher a row holds, padded as `z_id_t` lays it out; `None` for a free
    /// row.
    fn zid_of(&self, slot: usize) -> Option<[u8; ZID_MAX]> {
        let zid = self.round.as_ref()?.zid(slot);
        if zid.is_empty() {
            return None;
        }
        let mut padded = [0u8; ZID_MAX];
        for (to, from) in padded.iter_mut().zip(zid) {
            *to = *from;
        }
        Some(padded)
    }

    /// The publisher a row holds, as a get addresses it; `None` for a free row.
    fn ask_of(&self, slot: usize) -> Option<Ask> {
        let zid = self.zid_of(slot)?;
        Some(Ask { slot, zid })
    }

    /// The frame a payload makes: the payload itself under `frame-per-sample`; under `segmented`
    /// the whole frame on the piece that completes one, and `None` for any other piece. A reply's
    /// pieces are a stream of the query of its row, which has one at a time.
    fn join(&mut self, slot: Option<usize>, payload: &[u8]) -> Option<Joining> {
        let Some(joiner) = self.joiner.as_mut() else {
            return Some(Joining::Payload);
        };
        let joined = match slot {
            Some(slot) => joiner.reply(slot as u64, payload),
            None => joiner.live(payload),
        };
        match joined {
            Joined::Frame(frame) => Some(Joining::Frame(frame)),
            Joined::Pending | Joined::Unjoined => None,
        }
    }
}

/// A change of the round, handed it, the joining of the pieces under `segmented` and the clock's
/// present time; it answers the row of a publisher to be asked ([`Shared::changed`]).
type RoundChange<'c> = &'c mut dyn FnMut(
    &mut ReplaySubscriber<'static>,
    Option<&mut PieceJoiner>,
    Option<u32>,
) -> Option<usize>;

/// What a payload is, once joined: itself, or the frame its pieces make.
enum Joining {
    Payload,
    Frame(Vec<u8>),
}

impl Joining {
    fn bytes<'a>(&'a self, payload: &'a [u8]) -> &'a [u8] {
        match self {
            Self::Payload => payload,
            Self::Frame(frame) => frame,
        }
    }
}

impl Shared {
    /// A live sample arrived.
    fn live(&self, payload: &[u8]) {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        if state.round.is_none() {
            return;
        }
        let Some(joining) = state.join(None, payload) else {
            return;
        };
        let frame = joining.bytes(payload);
        let Some(round) = state.round.as_mut() else {
            return;
        };
        if round.live(frame) == LiveFate::Deliver {
            state.release(now);
            state.outlet.hand_on(frame, None, now);
        }
    }

    /// A reply of the query of row `slot` arrived.
    fn reply(&self, slot: usize, payload: &[u8]) {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        let Some(round) = state.round.as_mut() else {
            return;
        };
        if round.reply(slot, now) == ReplyFate::Late {
            return;
        }
        let Some(zid) = state.zid_of(slot) else {
            return;
        };
        let Some(joining) = state.join(Some(slot), payload) else {
            return;
        };
        let frame = joining.bytes(payload);
        match admit(
            &state.outlet.receiver,
            state.outlet.stream,
            frame,
            state.depth,
        ) {
            Admission::Duplicate => {
                state.dropped.duplicates = state.dropped.duplicates.saturating_add(1);
            }
            Admission::Stale => state.dropped.stale = state.dropped.stale.saturating_add(1),
            Admission::Judge => state.outlet.hand_on(frame, Some(zid), now),
        }
    }

    /// The query of row `slot` was answered with an error, refused or cut short: what it brought is
    /// not the whole.
    fn reply_failed(&self, slot: usize) {
        if let Some(round) = locked(&self.state).round.as_mut() {
            round.reply_failed(slot);
        }
    }

    /// One change of the round: `change` made at the clock's present time, every held sample it
    /// released handed on, and the publisher of the row it answers, which is to be asked. `change` is
    /// handed the joining of the pieces too, under `segmented`. Nothing for a dropped subscriber, whose
    /// round is gone.
    // One body for every change, which is what each asked in a body of its own.
    #[inline(never)]
    fn changed(&self, change: RoundChange<'_>) -> Option<Ask> {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        let next = change(state.round.as_mut()?, state.joiner.as_mut(), now);
        state.release(now);
        state.ask_of(next?)
    }

    /// The query of row `slot` came to its own deadline; what its round held is handed on.
    fn timed_out(&self, slot: usize) {
        self.changed(&mut |round, _, now| {
            round.timed_out(slot, now);
            None
        });
    }

    /// The query of row `slot` ended; the next publisher to ask, if one waits.
    fn query_ended(&self, slot: usize) -> Option<Ask> {
        self.changed(&mut |round, joiner, now| {
            if let Some(joiner) = joiner {
                joiner.close(slot as u64);
            }
            round.query_ended(slot, now)
        })
    }

    /// A queryable was declared on the replay key by `zid` under `declaration`; the publisher to
    /// ask, if it is to be asked now.
    fn appeared(&self, zid: &[u8], declaration: u64) -> Option<Ask> {
        self.changed(&mut |round, _, now| round.appeared(zid, declaration, now).ok().flatten())
    }

    /// The queryable `zid` declared under `declaration` was undeclared.
    fn gone(&self, zid: &[u8], declaration: u64) {
        self.changed(&mut |round, _, now| {
            round.gone(zid, declaration, now);
            None
        });
    }

    /// The watch told, from its start, of a queryable `zid` holds on the replay key under
    /// `declaration`; the publisher to ask, if the table holds none under that declaration and it is
    /// to be asked now.
    fn found(&self, zid: &[u8], declaration: u64) -> Option<Ask> {
        self.changed(&mut |round, _, now| round.found(zid, declaration, now).ok().flatten())
    }

    /// The watch lost `count` declarations: the rounds' picture of the publishers may be stale,
    /// which the counts tell the program, until the watch is declared again
    /// ([`Self::watch_again`]).
    fn lost(&self, count: u64) {
        {
            let mut guard = locked(&self.state);
            let dropped = &mut guard.dropped;
            dropped.declarations_lost = dropped.declarations_lost.saturating_add(count);
        }
        self.losses.fetch_add(1, Ordering::Release);
    }

    /// The session's tables miss declarations of `count` peers, as the watch's catch-up found: counted
    /// where no loss is, which may be the same ones. The watch is not declared again, as the next would
    /// be told the same.
    fn missed(&self, count: u64) {
        let mut guard = locked(&self.state);
        let dropped = &mut guard.dropped;
        dropped.declarations_lost = dropped.declarations_lost.max(count);
    }

    /// Declare the watch again where it told of a loss since it was declared, so what each peer holds
    /// is told from the start: `in_call` from inside a call of the watch's own, which stands until the
    /// new one does and is let go of as that call returns. Refused there, the session holding as many
    /// listeners as it admits, the old one stays and this is tried again at the next event or poll;
    /// from a poll the old one's place is given back first. One made while another thread, or this one
    /// further up, declares the watch leaves it to that one, or to the next event or poll.
    ///
    /// # Safety
    /// The session is one the program keeps open while the subscriber lives, and with `in_call` a call
    /// of the watch runs on this thread.
    unsafe fn watch_again(shared: &Counted<Self>, in_call: bool) {
        loop {
            let losses = shared.losses.load(Ordering::Acquire);
            let Some(mut watch) = shared.watch.try_lock() else {
                return;
            };
            if watch.over || watch.knows == losses {
                return;
            }
            let old = core::mem::replace(&mut watch.listener, no_listener());
            let old = if in_call {
                Some(old)
            } else {
                undeclare(old);
                None
            };
            if let Some(round) = locked(&shared.state).round.as_mut() {
                round.read_again();
            }
            if declare_watch(shared, &mut watch.listener) != Z_OK {
                if let Some(old) = old {
                    watch.listener = old;
                    if let Some(round) = locked(&shared.state).round.as_mut() {
                        round.not_read_again();
                    }
                }
                return;
            }
            watch.knows = losses;
            if let Some(old) = old {
                undeclare(old);
            }
        }
    }

    /// Look at the deadlines now, and hand on what a round that ended released.
    fn poll(&self) {
        self.changed(&mut |round, _, now| {
            round.poll(now);
            None
        });
    }
}

/// No listener.
fn no_listener() -> zext_owned_declaration_listener_t {
    // SAFETY: the null listener is all zero bytes, a null handle.
    unsafe { core::mem::zeroed() }
}

/// Undeclare `listener`, which this takes.
///
/// # Safety
/// `listener` is null or a listener of this library's, held by no one else.
unsafe fn undeclare(mut listener: zext_owned_declaration_listener_t) {
    zext_undeclare_declaration_listener(
        core::ptr::addr_of_mut!(listener).cast::<zext_moved_declaration_listener_t>(),
    );
}

/// Declare into `listener`, which holds none, the watch of the peers' queryables that tells
/// `shared`, a share of which goes with it.
///
/// # Safety
/// `shared.session` is a session the program keeps open while the subscriber lives.
unsafe fn declare_watch(
    shared: &Counted<Shared>,
    listener: &mut zext_owned_declaration_listener_t,
) -> ZResult {
    let mut closure: zext_owned_closure_declaration_event_t = core::mem::zeroed();
    // The closure door refuses only a null closure.
    zext_closure_declaration_event(
        &mut closure,
        Some(on_declaration),
        Some(on_share_drop),
        share_out(shared.clone()),
    );
    crate::ffi::step(|| {
        zext_declare_declaration_listener(
            &shared.session,
            listener,
            ZEXT_ENTITY_QUERYABLE,
            zext_closure_declaration_event_move(&mut closure),
            core::ptr::null(),
        )
    })
}

/// Ask the publisher `ask` names, and each that waited for the place of one whose query ended within
/// the call that asked it: a query the session refuses, having no room for it among others, is one that
/// failed, which its round is told. Called with no lock of the subscriber held.
///
/// # Safety
/// `shared.session` is a session the program keeps open while the subscriber lives.
unsafe fn ask(shared: &Counted<Shared>, mut ask: Ask) {
    loop {
        // A round's table and the places are of one length.
        let Some(place) = shared.places.all().get(ask.slot) else {
            return;
        };
        place.calling.store(true, Ordering::Relaxed);
        if query(shared, &ask, place) == Z_ERR_SYSTEM_OUT_OF_MEMORY {
            shared.no_room.store(true, Ordering::Release);
        }
        if place.calling.swap(false, Ordering::AcqRel) {
            // In flight, and gone on from as it ends.
            return;
        }
        match shared.query_ended(ask.slot) {
            Some(next) => ask = next,
            None => return,
        }
    }
}

/// Ask the publisher `ask` names by a get on the replay key, whose reply closure, over the row's
/// `place`, tells the subscriber of each reply and of the end, within this call for a get the session
/// refuses, as it does once the subscriber was dropped. Answers what the get did.
///
/// # Safety
/// As [`ask`]; no query of the row is in flight.
unsafe fn query(shared: &Counted<Shared>, ask: &Ask, place: &RowQuery) -> ZResult {
    // The loan is held under its lock for the call, which hands the program nothing. A session that
    // tells nothing ahead tells its declarations as it does, and is asked all the same.
    if let Some(subscriber) = locked(&shared.told_first).as_ref() {
        let _ = crate::ffi::aside(|| zext_interface_tell_subscriber_first(subscriber));
    }
    place
        .share
        .store(share_out(shared.clone()), Ordering::Release);
    let context = core::ptr::from_ref(place).cast_mut().cast::<c_void>();
    let mut view: z_view_keyexpr_t = core::mem::zeroed();
    let key = &shared.replay_key;
    let viewed = crate::ffi::aside(|| {
        z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast::<c_char>(), key.len())
    });
    if viewed != Z_OK {
        // The key was checked when the subscriber was made; a query that cannot be asked is refused.
        shared.reply_failed(place.slot);
        on_reply_drop(context);
        return viewed;
    }
    let mut callback: z_owned_closure_reply_t = core::mem::zeroed();
    // The closure door refuses only a null closure.
    z_closure_reply(&mut callback, Some(on_reply), Some(on_reply_drop), context);
    let mut options: z_get_options_t = core::mem::zeroed();
    z_get_options_default(&mut options);
    options.target = Z_QUERY_TARGET_ALL;
    options.consolidation.mode = Z_CONSOLIDATION_MODE_NONE;
    options.timeout_ms = shared.get_timeout_ms;
    let peer = z_id_t { id: ask.zid };
    let mut ext: zext_get_options_t = core::mem::zeroed();
    ext.struct_size = core::mem::size_of::<zext_get_options_t>();
    zext_get_options_default(&mut ext);
    ext.ended = Some(on_reply_end);
    // A session that addresses no get to one node asks every node.
    if session_facts(&shared.session).is_ok_and(|facts| facts.targeted_query) {
        ext.destination = &peer;
    }
    // The callback is consumed on every path: a get refused or never sent is told its end and runs
    // its drop.
    shared.queries.with(|token| {
        options.cancellation_token = token;
        crate::ffi::aside(|| {
            zext_get(
                &shared.session,
                z_view_keyexpr_loan(&view),
                core::ptr::null(),
                z_closure_reply_move(&mut callback),
                &mut options,
                &ext,
            )
        })
    })
}

/// The place of the query a reply callback is called for, and what the callbacks share.
///
/// # Safety
/// `context` is the place [`query`] made the closure over, whose drop has not run.
unsafe fn asked_at<'a>(context: *mut c_void) -> (&'a RowQuery, &'a Shared) {
    let place = &*context.cast_const().cast::<RowQuery>();
    let shared = place.share.load(Ordering::Acquire);
    (place, &*shared.cast_const().cast::<Shared>())
}

/// A get's reply: a sample of the publisher's ring, or the error that says no whole answer comes.
unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let (place, shared) = asked_at(context);
    let _ = catch(|| {
        if !z_reply_is_ok(reply) {
            shared.reply_failed(place.slot);
            return;
        }
        let Some(payload) = payload_bytes(z_sample_payload(z_reply_ok(reply))) else {
            return;
        };
        shared.reply(place.slot, payload);
    });
}

/// How a get ended, told before it is over: at its own deadline, which is the round's, and the round
/// ends by its time; the error reply before it, whose words a publisher may answer too, says less.
/// One that ended in any way but answered brought a part at most: refused by the session, none, or
/// cut by its close.
unsafe extern "C" fn on_reply_end(end: zext_get_end_t, context: *mut c_void) {
    let (place, shared) = asked_at(context);
    let _ = catch(|| match end {
        ZEXT_GET_ANSWERED => {}
        ZEXT_GET_TIMED_OUT => shared.timed_out(place.slot),
        _ => shared.reply_failed(place.slot),
    });
}

/// A get is over: tell the round, and ask the publisher that waited for its room, or leave both to the
/// call that asked the get where it is still under way.
unsafe extern "C" fn on_reply_drop(context: *mut c_void) {
    let place = &*context.cast_const().cast::<RowQuery>();
    // Held to the end of this call, as the place lies in what it shares.
    let shared = share_of::<Shared>(place.share.swap(core::ptr::null_mut(), Ordering::AcqRel));
    if place.calling.swap(false, Ordering::AcqRel) {
        return;
    }
    let _ = catch(|| {
        if let Some(next) = shared.query_ended(place.slot) {
            ask(&shared, next);
        }
    });
}

/// A live sample of the message.
unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let shared = &*context.cast_const().cast::<Shared>();
    let _ = catch(|| {
        if let Some(payload) = payload_bytes(z_sample_payload(sample)) {
            shared.live(payload);
        }
    });
}

/// The subscriber's or the watch's drop: release its share of the state.
unsafe extern "C" fn on_share_drop(context: *mut c_void) {
    drop(share_of::<Shared>(context));
}

/// What an event of the watch means to the subscriber.
#[derive(Debug, PartialEq, Eq)]
enum Heard<'a> {
    /// A queryable on the replay key, declared by the zenoh id under the declaration.
    Appeared(&'a [u8], u64),
    /// One the zenoh id held as the watch was declared.
    Found(&'a [u8], u64),
    /// The queryable the zenoh id declared under the declaration, retracted.
    Gone(&'a [u8], u64),
    /// Declarations the watch lost, this many.
    Lost(u64),
    /// Declarations the session holds no row of, of this many peers at least.
    Missed(u64),
    /// Nothing the subscriber watches for.
    Nothing,
}

/// What `event` means to a subscriber whose publishers declare their queryables on `replay_key`.
///
/// # Safety
/// The key of a `ZEXT_DECLARATION_DECLARED` is null or `keyexpr_len` readable bytes.
unsafe fn heard<'a>(event: &'a zext_declaration_event_t, replay_key: &[u8]) -> Heard<'a> {
    // A reply names its publisher with the id's trailing zero bytes cut.
    let id = &event.node.id;
    let zid = id
        .iter()
        .rposition(|byte| *byte != 0)
        .and_then(|last| id.get(..=last))
        .unwrap_or_default();
    match event.kind {
        ZEXT_DECLARATION_DECLARED => {
            if event.keyexpr.is_null() {
                return Heard::Nothing;
            }
            let key = core::slice::from_raw_parts(event.keyexpr.cast::<u8>(), event.keyexpr_len);
            if key != replay_key {
                Heard::Nothing
            } else if event.phase == ZEXT_DECLARATION_PHASE_INITIAL {
                Heard::Found(zid, event.id)
            } else {
                Heard::Appeared(zid, event.id)
            }
        }
        ZEXT_DECLARATION_UNDECLARED => Heard::Gone(zid, event.id),
        ZEXT_DECLARATION_LOST if event.phase == ZEXT_DECLARATION_PHASE_INITIAL => {
            Heard::Missed(event.id)
        }
        ZEXT_DECLARATION_LOST => Heard::Lost(event.id),
        _ => Heard::Nothing,
    }
}

/// A declaration the listener was told: a replay queryable appearing or leaving, or what it lost.
/// `E` is the event as the closure's call names it, which is this record.
unsafe extern "C" fn on_declaration<E>(event: *const E, context: *mut c_void) {
    // The listener holds the share; this borrows it, to hand a clone to a get.
    let shared = ManuallyDrop::new(share_of::<Shared>(context));
    let event = &*event.cast::<zext_declaration_event_t>();
    let _ = catch(|| {
        let next = match heard(event, shared.replay_key.as_bytes()) {
            Heard::Appeared(zid, declaration) => shared.appeared(zid, declaration),
            Heard::Found(zid, declaration) => shared.found(zid, declaration),
            Heard::Gone(zid, declaration) => {
                shared.gone(zid, declaration);
                None
            }
            Heard::Lost(count) => {
                shared.lost(count);
                None
            }
            Heard::Missed(count) => {
                shared.missed(count);
                None
            }
            Heard::Nothing => None,
        };
        if let Some(next) = next {
            ask(&shared, next);
        }
        Shared::watch_again(&shared, true);
    });
}

/// A count of the C interface as a quota: `0` is no bound, any other number the most admitted.
pub(crate) fn quota_of_count(count: usize) -> Quota {
    if count == 0 {
        Quota::UNBOUNDED
    } else {
        Quota::at_most(count)
    }
}

/// The C form of a phase.
fn phase_code(phase: Phase) -> zext_replay_round_phase_t {
    match phase {
        Phase::Idle => ZEXT_REPLAY_ROUND_IDLE,
        Phase::Asking => ZEXT_REPLAY_ROUND_ASKING,
        Phase::Answering => ZEXT_REPLAY_ROUND_ANSWERING,
        Phase::Abandoned => ZEXT_REPLAY_ROUND_ABANDONED,
        Phase::Live => ZEXT_REPLAY_ROUND_LIVE,
    }
}

/// The code of a refusal to make the round.
fn create_code(refusal: CreateRefused) -> ZResult {
    match refusal {
        CreateRefused::NoSlots
        | CreateRefused::DeadlineOutOfRange
        | CreateRefused::NoHoldStore
        | CreateRefused::HoldCellTooLarge => Z_EINVAL,
    }
}

/// The handle behind a loaned subscriber; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned subscriber of this library.
unsafe fn handle_of<'a>(this_: *const zext_loaned_replay_subscriber_t) -> Option<&'a Handle> {
    if this_.is_null() {
        return None;
    }
    let handle = (*this_).handle;
    if handle.is_null() {
        return None;
    }
    Some(&*handle.cast::<Handle>())
}

/// The defaults [`zext_replay_subscriber_options_default`] writes.
const SUBSCRIBER_DEFAULTS: Defaults = defaults!(sized zext_replay_subscriber_options_t, &[
    preset!(zext_replay_subscriber_options_t, depth: usize = 1),
]);

/// Fill in the default subscriber options: no publisher and no sample kept, a depth of 1, the querier's bound, stream
/// 0, the library's clock, and no deadlines (the program states them).
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_options_default(
    this_: *mut zext_replay_subscriber_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), SUBSCRIBER_DEFAULTS) };
}

/// What a subscriber of `options` lays in the program's storage: a row per publisher, behind them the
/// place of each publisher's query, and the store of the live samples it holds. `None` for a size past what an object may take, `Z_EINVAL`
/// for no publisher.
fn table_of(options: &zext_replay_subscriber_options_t) -> Result<Option<Table>, ZResult> {
    if options.slot_count == 0 {
        return Err(Z_EINVAL);
    }
    let laid = || {
        let held = held_bytes(options.held_count, options.held_cell)?;
        let rows = Layout::array::<PublisherSlot>(options.slot_count).ok()?;
        let places = Layout::array::<RowQuery>(options.slot_count).ok()?;
        let (queried, _) = rows.extend(places).ok()?;
        let (whole, _) = queried.extend(Layout::array::<u8>(held).ok()?).ok()?;
        Some(Table { held, whole })
    };
    Ok(laid())
}

/// The storage [`table_of`] answers.
struct Table {
    /// The bytes of the held samples' store.
    held: usize,
    /// The whole of it.
    whole: Layout,
}

/// How many bytes of storage a subscriber of `options` takes, wherever they start, written to `out`,
/// which is 0 on every error: what `slot_count`, `held_count` and `held_cell` say, whatever the
/// session's `replay-live-before-answer` policy.
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `options` or `out`; `Z_EINVAL` for a `slot_count` of 0 or
/// a `struct_size` short of the options; `ZEXT_ERR_UNSUPPORTED` for longer options with a member this
/// build does not have; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size past what an object may take.
///
/// # Safety
/// `options` is null or valid; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_storage_size(
    options: *const zext_replay_subscriber_options_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let table = crate::sized_in::read_in(options).and_then(|options| table_of(&options));
        size_into(out, table.map(|table| Some(Lent::told(table?.whole))))
    })
}

/// Leave in `joiner` what joins the pieces `profile` describes, or answer the code its subscriber is
/// refused with. Out of line, as [`undeclared`] is: a joiner is made in this frame.
///
/// # Safety
/// `profile` is null or a NUL-terminated C string.
#[inline(never)]
unsafe fn join_into(
    joiner: &mut Option<PieceJoiner>,
    profile: *const c_char,
) -> Result<(), ZResult> {
    if profile.is_null() {
        return Err(Z_ERR_NULL);
    }
    let profile = utf8_arg(profile).ok_or(Z_EINVAL)?;
    *joiner = Some(PieceJoiner::new(profile).map_err(|why| {
        if why.is_no_room() {
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        } else {
            Z_ERR_CONFIG_INVALID_VALUE
        }
    })?);
    Ok(())
}

/// The state of the subscriber [`zext_replay_subscriber_new_in`] is asked for, nothing declared of it
/// yet, and the key its samples come on, left in `view`; what the door answers where it is refused.
/// A frame of its own, gone before anything is declared: what is declared runs the program's calls
/// and the session's deepest ones.
///
/// # Safety
/// As for [`zext_replay_subscriber_new_in`].
#[inline(never)]
#[allow(clippy::too_many_arguments)]
unsafe fn undeclared(
    this_: *mut zext_owned_replay_subscriber_t,
    storage: *mut c_void,
    len: usize,
    session: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    suffix: *const c_char,
    receiver: *mut zext_moved_e2e_receiver_t,
    callback: *mut zext_moved_closure_replay_sample_t,
    options: *const zext_replay_subscriber_options_t,
    view: &mut z_view_keyexpr_t,
) -> Result<Box<Handle>, ZResult> {
    // Both are the subscriber's from here: a refusal below drops them as it returns.
    let receiver = take_boxed_receiver(receiver);
    let callback = SampleClosure::take(callback);
    if this_.is_null() {
        return Err(Z_ERR_NULL);
    }
    *this_ = zext_owned_replay_subscriber_t::null_value();
    let Some(receiver) = receiver else {
        return Err(Z_ERR_NULL);
    };
    let Some(callback) = callback else {
        return Err(Z_ERR_NULL);
    };
    let Some(mut storage) = Lent::new(storage, len) else {
        return Err(Z_ERR_NULL);
    };
    if keyexpr.is_null() || suffix.is_null() || options.is_null() {
        return Err(Z_ERR_NULL);
    }
    let facts = replay_facts(session)?;
    let policy = facts.policy;
    let (Some(key), Some(suffix)) = (keyexpr_text(keyexpr), utf8_arg(suffix)) else {
        return Err(Z_EINVAL);
    };
    let Ok(replay_key) = try_sentence![key, suffix] else {
        return Err(Z_ERR_SYSTEM_OUT_OF_MEMORY);
    };
    // Every round asks under the replay key: a text no view holds is refused now, as the round
    // would find it, and not left to rounds that ask nothing.
    for text in [replay_key.as_str(), key] {
        let made = crate::ffi::step(|| {
            z_view_keyexpr_from_substr(view, text.as_ptr().cast::<c_char>(), text.len())
        });
        if made != Z_OK {
            return Err(made);
        }
    }
    let options = crate::sized_in::read_in(options)?;
    let mut joiner = None;
    if policy.reply_shape == ReplayReplyShape::Segmented {
        join_into(&mut joiner, options.segment_profile)?;
    }
    let table = table_of(&options)?;
    if options.depth == 0 {
        return Err(Z_EINVAL);
    }
    // Both are counts of the C interface, `0` for no bound, read as quotas here and nowhere
    // else; the subscriber is bound by the tighter of the two.
    let quota = quota_of_count(options.max_in_flight).tighter(quota_of_count(facts.pending_max));
    let clock = Clock::of(options.time_base)?;
    // A size past what an object may take is more than any storage has.
    let need = (table.as_ref()).map_or(usize::MAX, |table| Lent::told(table.whole));
    let parts = || {
        let table = table.filter(|table| storage.lay(table.whole).is_some())?;
        let rows = storage.carve(options.slot_count, || PublisherSlot::EMPTY)?;
        let mut slot = 0;
        let places = storage.carve(options.slot_count, || {
            let place = RowQuery {
                share: AtomicPtr::new(core::ptr::null_mut()),
                slot,
                calling: AtomicBool::new(false),
            };
            slot = slot.wrapping_add(1);
            place
        })?;
        Some((rows, places, storage.carve(table.held, || 0u8)?))
    };
    let Some((rows, places, held)) = parts() else {
        return Err(crate::ffi::short_storage(need, len));
    };
    let deadlines = Deadlines {
        progress: options.progress_ms,
        round: options.round_ms,
    };
    let mut round = match ReplaySubscriber::new(
        rows,
        held,
        options.held_cell,
        deadlines,
        quota,
        policy.live_before_answer,
        clock.now(),
    ) {
        Ok(round) => Some(round),
        Err(why) => return Err(create_code(why)),
    };
    let places = RowQueries(NonNull::from(places));
    let queries = QueriesToken::new().ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    let mut room = Counted::<Shared>::try_room().ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    write_fields!(room.place().as_mut_ptr(), Shared {
        // The loan's words, copied as a C program copies the struct its header declares.
        session: core::ptr::read(session),
        replay_key: replay_key,
        get_timeout_ms: u64::from(options.round_ms),
        told_first: ThreadsMutex::for_threads(None),
        watch: ThreadsMutex::for_threads(Watch {
            listener: no_listener(),
            knows: 0,
            over: false,
        }),
        losses: AtomicU32::new(0),
        no_room: AtomicBool::new(false),
        queries: queries,
        places: places,
    } in_place {
        // The long values are taken where they lie: the closure would carry a copy of what it is given.
        state => |at: *mut ThreadsMutex<State>| {
            let state = ThreadsMutex::init_lock_at(NonNull::new_unchecked(at)).as_ptr();
            write_fields!(state, State {
                round: round.take(),
                depth: options.depth,
                clock: clock,
                dropped: Dropped::default(),
                joiner: joiner.take(),
            } in_place {
                outlet => |at: *mut Outlet| {
                    write_fields!(at, Outlet {
                        receiver: unlocked(*receiver),
                        stream: options.stream,
                        callback: callback,
                    } in_place {});
                },
            });
        },
    });
    // SAFETY: written whole just above.
    let shared = room.filled();
    heap_box(|| Handle {
        shared,
        subscriber: core::mem::zeroed(),
    })
    .map_err(|_| Z_ERR_SYSTEM_OUT_OF_MEMORY)
}

/// A replay subscriber of `keyexpr` on `session` in the `len` bytes at `storage`: it subscribes to the key, watches for the
/// publishers' queryables on the key followed by `suffix` (the program's data, NUL-terminated,
/// appended as it is), asks each as it appears, and hands every sample to `callback`, judged by
/// `receiver`, which it takes. The session's policies are read once, here.
///
/// The library takes `receiver` and `callback` on every path, and leaves the program's null: a
/// refusal drops both and leaves `this_` the gravestone. One made after a publisher was asked drops
/// the closure as [`zext_replay_subscriber_drop`] does, which may be after this returns. Returns
/// `Z_ERR_NULL` for a null `this_`, session, keyexpr, suffix, receiver (or its gravestone),
/// closure (or one of no call), storage or options, or the gravestone of a time base; `ZEXT_ERR_UNSUPPORTED` for a time base in a build without the time
/// base's doors;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `Z_EINVAL` for a suffix that is not UTF-8, no
/// `slot_count`, a deadline of 0 or past 2147483647, a depth of 0, a `len` short of what
/// `zext_replay_subscriber_storage_size` answers, under `hold-back` a `held_count` or a `held_cell` of
/// 0 or a cell past 2^32 - 1, or a segment profile that is not UTF-8; `Z_EINVAL` for a
/// suffixed key that is not a key expression; under `replay-reply-shape = segmented`, `Z_ERR_NULL`
/// for no segment profile and `_Z_ERR_CONFIG_INVALID_VALUE` for one refused;
/// `ZEXT_ERR_UNSUPPORTED` for a session whose replay policy has a value this door does not know
/// (a core of a later extension interface); `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room
/// for the subscriber, or the session none for the query of a publisher that stands already and is
/// asked before this returns; otherwise what declaring the subscriber or the watch answers.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes, left to the subscriber until
/// the closure's drop runs; `session` and `keyexpr` are null or loans of this library, the session
/// kept open until the subscriber is dropped; `suffix` is null or a NUL-terminated C string;
/// `receiver` is null or a moved receiver; `options` is null or valid, its time base null or a
/// loan of a live one; `callback` is null or a moved closure, safe to call as the module doc says.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_replay_subscriber_new_in(
    this_: *mut zext_owned_replay_subscriber_t,
    storage: *mut c_void,
    len: usize,
    session: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    suffix: *const c_char,
    receiver: *mut zext_moved_e2e_receiver_t,
    callback: *mut zext_moved_closure_replay_sample_t,
    options: *const zext_replay_subscriber_options_t,
) -> ZResult {
    guarded(|| {
        let mut view: z_view_keyexpr_t = core::mem::zeroed();
        let made = undeclared(
            this_, storage, len, session, keyexpr, suffix, receiver, callback, options, &mut view,
        );
        // Its place is taken before anything is declared.
        let mut handle = match made {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        let Handle { shared, subscriber } = &mut *handle;
        let mut sample_closure: z_owned_closure_sample_t = core::mem::zeroed();
        // The closure door refuses only a null closure.
        z_closure_sample(
            &mut sample_closure,
            Some(on_sample),
            Some(on_share_drop),
            share_out(shared.clone()),
        );
        let declared = crate::ffi::step(|| {
            z_declare_subscriber(
                &shared.session,
                subscriber,
                z_view_keyexpr_loan(&view),
                z_closure_sample_move(&mut sample_closure),
                core::ptr::null(),
            )
        });
        if declared != Z_OK {
            free_replay_subscriber(Box::into_raw(handle).cast::<c_void>());
            return declared;
        }
        // The loan's words, as the session's above, before the watch hears of a publisher to ask.
        *locked(&shared.told_first) = Some(core::ptr::read(z_subscriber_loan(subscriber)));
        let watched = declare_watch(shared, &mut locked(&shared.watch).listener);
        if watched != Z_OK {
            free_replay_subscriber(Box::into_raw(handle).cast::<c_void>());
            return watched;
        }
        // For a loss it told of while it was being declared.
        Shared::watch_again(shared, false);
        // A publisher that stood already was asked by the watch, whose answer says nothing of it.
        if shared.no_room.load(Ordering::Acquire) {
            free_replay_subscriber(Box::into_raw(handle).cast::<c_void>());
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        }
        (*this_).handle = Box::into_raw(handle).cast::<c_void>();
        Z_OK
    })
}

/// Look at the deadlines now: a round whose progress or round deadline passed is abandoned, and
/// held samples it releases are handed on, on this thread, before this returns. `Z_ERR_NULL` for
/// a null subscriber or the gravestone. A watch that lost declarations while the session held as many
/// listeners as it admits is declared again here, in its own place.
///
/// # Safety
/// `this_` is null or a loaned subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_poll(
    this_: *const zext_loaned_replay_subscriber_t,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        handle.shared.poll();
        Shared::watch_again(&handle.shared, false);
        Z_OK
    })
}

/// Where the round stands, written to `out`: `ZEXT_REPLAY_ROUND_IDLE`, `_ASKING`, `_ANSWERING`,
/// `_ABANDONED` or `_LIVE`. `Z_ERR_NULL` for a null subscriber, the gravestone or a null `out`;
/// `out` is 0 on an error.
///
/// # Safety
/// `this_` is null or a loaned subscriber; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_get_phase(
    this_: *const zext_loaned_replay_subscriber_t,
    out: *mut zext_replay_round_phase_t,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        *out = 0;
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        match locked(&handle.shared.state).round.as_ref() {
            Some(round) => {
                *out = phase_code(round.phase());
                Z_OK
            }
            None => Z_ERR_NULL,
        }
    })
}

/// What the subscriber counted, written to `out`. `Z_ERR_NULL` for a null subscriber, the
/// gravestone or a null `out`; `Z_EINVAL` for a `struct_size` short of the base, nothing written
/// then.
///
/// # Safety
/// `this_` is null or a loaned subscriber; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_get_counts(
    this_: *const zext_loaned_replay_subscriber_t,
    out: *mut zext_replay_subscriber_counts_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        let state = locked(&handle.shared.state);
        let Some(round) = state.round.as_ref() else {
            return Z_ERR_NULL;
        };
        let counts = round.counts();
        out.put(&zext_replay_subscriber_counts_t {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: 0,
            late_replies: counts.late_replies,
            unknown_replies: counts.unknown_replies,
            duplicates: state.dropped.duplicates,
            stale: state.dropped.stale,
            held: counts.held,
            table_full: counts.table_full,
            abandoned: counts.abandoned(),
            abandoned_no_progress: counts.abandoned_no_progress,
            abandoned_round_time: counts.abandoned_round_time,
            abandoned_hold_full: counts.abandoned_hold_full,
            abandoned_query_failed: counts.abandoned_query_failed,
            frames_given_up: state.joiner.as_ref().map_or(0, PieceJoiner::abandoned),
            unjoined_pieces: state.joiner.as_ref().map_or(0, PieceJoiner::unjoined),
            declarations_lost: state.dropped.declarations_lost,
        });
        Z_OK
    })
}

/// Borrow a subscriber. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_loan(
    this_: *const zext_owned_replay_subscriber_t,
) -> *const zext_loaned_replay_subscriber_t {
    this_.cast::<zext_loaned_replay_subscriber_t>()
}

/// The moved form of a subscriber, for `zext_replay_subscriber_drop`: a cast, which nulls
/// nothing.
///
/// # Safety
/// `this_` is null or an owned subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_move(
    this_: *mut zext_owned_replay_subscriber_t,
) -> *mut zext_moved_replay_subscriber_t {
    this_.cast::<zext_moved_replay_subscriber_t>()
}

/// Stop the subscriber and leave the gravestone: nothing is handed on once this returns, the
/// watch and the subscription are undeclared, and its queries still in flight are ended. The
/// program's storage is its own again only once the closure's drop has run. This does not wait for
/// that: the drop may run after this returns, whenever a callback of the library's for this
/// subscriber is still running then, on another thread too or around this very call, as the time
/// base's hold goes. A second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_drop(this_: *mut zext_moved_replay_subscriber_t) {
    crate::abi::owned_row!(drop zext_owned_replay_subscriber_t, zext_replay_subscriber_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_replay_subscriber_t>::facts());
}

/// Let go of the subscriber a live handle holds: its watch is undeclared, its queries in flight are
/// ended, its subscription is undeclared, and its callback goes after them.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_replay_subscriber(handle: *mut c_void) {
    let mut handle = Box::from_raw(handle.cast::<Handle>());
    // The round is gone, so a callback that comes after hands nothing on. Taken under the lock, so none
    // runs the program's closure now.
    locked(&handle.shared.state).round = None;
    let listener = {
        let mut watch = locked(&handle.shared.watch);
        watch.over = true;
        core::mem::replace(&mut watch.listener, no_listener())
    };
    undeclare(listener);
    *locked(&handle.shared.told_first) = None;
    handle.shared.queries.cancel();
    crate::ffi::aside(|| z_undeclare_subscriber(z_subscriber_move(&mut handle.subscriber)));
    // The program's closure goes with the last share of `Shared`, as this `handle` goes or, where a
    // callback of a query still runs, as that callback returns.
}

crate::abi::impl_type_facts!(
    zext_owned_replay_subscriber_t,
    Some(free_replay_subscriber as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_replay_subscriber_null(
    this_: *mut zext_owned_replay_subscriber_t,
) {
    crate::abi::owned_row!(
        null zext_owned_replay_subscriber_t,
        zext_internal_replay_subscriber_null,
    );
    if !this_.is_null() {
        *this_ = zext_owned_replay_subscriber_t::null_value();
    }
}

/// Whether the slot holds a subscriber.
///
/// # Safety
/// `this_` is null or an owned subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_replay_subscriber_check(
    this_: *const zext_owned_replay_subscriber_t,
) -> bool {
    crate::abi::owned_row!(
        check zext_owned_replay_subscriber_t,
        zext_internal_replay_subscriber_check,
    );
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

// A watch declared again, over the simulated world, which the library of the doors alone has not.
#[cfg(all(
    test,
    not(wz_additional_library),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "config-policy",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
#[path = "replay_subscriber/watch_tests.rs"]
mod watch_tests;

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
            SUBSCRIBER_DEFAULTS,
            &zext_replay_subscriber_options_t::default(),
            |a, b| {
                (
                    a.struct_size,
                    a.slot_count,
                    a.held_count,
                    a.held_cell,
                    a.depth,
                ) == (
                    b.struct_size,
                    b.slot_count,
                    b.held_count,
                    b.held_cell,
                    b.depth,
                ) && (a.max_in_flight, a.stream, a.progress_ms, a.round_ms)
                    == (b.max_in_flight, b.stream, b.progress_ms, b.round_ms)
                    && (a.time_base, a.segment_profile) == (b.time_base, b.segment_profile)
            },
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_replay_subscriber_options_default(at) },
        );
        crate::sized_in::the_size_rule_holds(
            &zext_replay_subscriber_options_t::default(),
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes.
                unsafe { crate::sized_in::read_in(at) }.map_or_else(|code| code, |_| Z_OK)
            },
        );
    }
    use super::*;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_sample_has_the_layout_the_header_declares() {
        use core::mem::size_of;
        assert_eq!(size_of::<zext_e2e_verdict_t>(), 88);
        assert_eq!(size_of::<zext_replay_sample_t>(), 56);
    }

    /// The counts are refused, untouched, to a struct a byte short of theirs, before the
    /// subscriber is read. Turned red by a write before the size is read.
    #[test]
    fn counts_short_of_their_struct_are_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_replay_subscriber_counts_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no subscriber is named.
                unsafe { zext_replay_subscriber_get_counts(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
    }

    /// The struct of a program that has no count of a cause, 88 bytes, holds other counts where the
    /// causes lie: it is refused, untouched, and not written up to its size. Turned red by a base that
    /// ends short of the base.
    #[test]
    fn a_counts_struct_with_no_causes_is_refused_untouched() {
        let mut out = zext_replay_subscriber_counts_t {
            struct_size: 88,
            frames_given_up: 7,
            ..zext_replay_subscriber_counts_t::default()
        };
        let before = out;
        // SAFETY: `out` is a live struct longer than it states; no subscriber is named.
        let read = unsafe { zext_replay_subscriber_get_counts(core::ptr::null(), &mut out) };
        assert_eq!(read, Z_EINVAL);
        assert_eq!(out, before);
    }

    /// What the watch's events mean to the subscriber: a queryable on its key appearing, any
    /// retraction, and a loss with its count, apart from what the tables missed as the catch-up
    /// ended; a declaration on another key means nothing. Turned red by a loss read as nothing, or by
    /// what the tables miss read as a loss, whose watch is declared again without end.
    #[test]
    fn a_loss_is_heard_with_its_count() {
        let key = b"demo/replay/@r";
        let other = b"demo/other";
        let event = |kind: u8, id: u64, keyexpr: Option<&[u8]>| zext_declaration_event_t {
            struct_size: core::mem::size_of::<zext_declaration_event_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            kind,
            entity: ZEXT_ENTITY_QUERYABLE,
            reserved: [0; 5],
            id,
            keyexpr: keyexpr.map_or(core::ptr::null(), |key| key.as_ptr().cast()),
            keyexpr_len: keyexpr.map_or(0, <[u8]>::len),
            // The literal every build of this file has: one of its two crates' `z_id_t` alone
            // reads a wire id.
            node: crate::zid::z_id_t {
                id: core::array::from_fn(|at| if at < 2 { 7 } else { 0 }),
            },
            phase: 0,
        };
        let declared = event(ZEXT_DECLARATION_DECLARED, 3, Some(key));
        let held = zext_declaration_event_t {
            phase: ZEXT_DECLARATION_PHASE_INITIAL,
            ..declared
        };
        let elsewhere = event(ZEXT_DECLARATION_DECLARED, 4, Some(other));
        let gone = event(ZEXT_DECLARATION_UNDECLARED, 3, None);
        let lost = event(ZEXT_DECLARATION_LOST, 5, None);
        let missed = zext_declaration_event_t {
            phase: ZEXT_DECLARATION_PHASE_INITIAL,
            ..lost
        };
        // SAFETY: each key is null or the bytes of a live slice of its length.
        unsafe {
            assert_eq!(heard(&declared, key), Heard::Appeared(&[7, 7], 3));
            assert_eq!(heard(&held, key), Heard::Found(&[7, 7], 3));
            assert_eq!(heard(&elsewhere, key), Heard::Nothing);
            assert_eq!(heard(&gone, key), Heard::Gone(&[7, 7], 3));
            assert_eq!(heard(&lost, key), Heard::Lost(5));
            assert_eq!(heard(&missed, key), Heard::Missed(5));
        }
    }

    /// A subscriber's storage is a row of 32 bytes and a query's place per publisher, a cell of the sample and its four
    /// bytes of header for each one held, and the seven bytes the rows' alignment may skip. Turned
    /// red by a count left out, or a size past the address space taken for one.
    #[test]
    fn a_subscribers_storage_is_its_rows_and_the_samples_it_holds() {
        let told = |slot_count, held_count, held_cell| {
            let options = zext_replay_subscriber_options_t {
                slot_count,
                held_count,
                held_cell,
                ..zext_replay_subscriber_options_t::default()
            };
            let mut size = 7;
            // SAFETY: both are locals.
            let answer = unsafe { zext_replay_subscriber_storage_size(&options, &mut size) };
            (answer, size)
        };
        let rows = 2 * (32 + core::mem::size_of::<RowQuery>());
        assert_eq!(told(2, 0, 0), (Z_OK, rows + 7));
        assert_eq!(told(2, 0, 16), (Z_OK, rows + 7));
        assert_eq!(told(2, 3, 16), (Z_OK, rows + 3 * 20 + 7));
        assert_eq!(told(0, 3, 16), (Z_EINVAL, 0));
        for past in [
            told(usize::MAX, 0, 0),
            told(1, usize::MAX, 1),
            told(1, 1, usize::MAX),
            told(1, 1, isize::MAX as usize),
        ] {
            assert_eq!(past, (Z_ERR_SYSTEM_OUT_OF_MEMORY, 0));
        }
        let mut size = 7;
        // SAFETY: the options are null, and `size` is a local.
        let none = unsafe { zext_replay_subscriber_storage_size(core::ptr::null(), &mut size) };
        assert_eq!((none, size), (Z_ERR_NULL, 0));
    }

    /// A sample's verdict states its own size, as a struct the program sized would, judged or
    /// not.
    #[test]
    fn a_samples_verdict_states_its_size() {
        assert_eq!(
            zext_e2e_verdict_t::default().struct_size,
            core::mem::size_of::<zext_e2e_verdict_t>()
        );
    }

    /// A count of the C interface is read once as a quota, `0` as no bound, and the subscriber is
    /// bound by the tighter of the program's count and the querier's.
    #[test]
    fn a_count_of_zero_is_no_bound_and_the_tighter_count_bounds() {
        assert_eq!(quota_of_count(0), Quota::UNBOUNDED);
        assert_eq!(quota_of_count(3), Quota::at_most(3));
        assert_eq!(
            quota_of_count(0).tighter(quota_of_count(0)),
            Quota::UNBOUNDED,
            "neither bounds"
        );
        assert_eq!(
            quota_of_count(0).tighter(quota_of_count(4)),
            Quota::at_most(4)
        );
        assert_eq!(
            quota_of_count(2).tighter(quota_of_count(0)),
            Quota::at_most(2)
        );
        assert_eq!(
            quota_of_count(5).tighter(quota_of_count(4)),
            Quota::at_most(4)
        );
    }

    #[test]
    fn every_phase_has_a_code_of_its_own() {
        let codes = [
            phase_code(Phase::Idle),
            phase_code(Phase::Asking),
            phase_code(Phase::Answering),
            phase_code(Phase::Abandoned),
            phase_code(Phase::Live),
        ];
        assert_eq!(codes, [0, 1, 2, 3, 4]);
    }

    /// The door takes the program's closure and receiver on every path: each refusal runs the
    /// closure's drop once, before it returns, leaves the program's closure null and the subscriber
    /// the gravestone; a closure of no call is refused as none. Turned red by a refusal that keeps
    /// the closure, drops it twice, or leaves the program's set.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn every_refusal_runs_the_closures_drop_once_and_leaves_the_gravestone() {
        use crate::closures::{zext_closure_replay_sample, zext_replay_sample_t as Event};
        use std::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_sample(_: *const Event, _: *mut c_void) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let closure = |call: bool| {
            // SAFETY: all-zero bytes are the null closure, which the door then writes.
            let mut closure: zext_owned_closure_replay_sample_t = unsafe { core::mem::zeroed() };
            let call = call.then_some(on_sample as unsafe extern "C" fn(_, _));
            // SAFETY: a local closure.
            let made = unsafe {
                zext_closure_replay_sample(&mut closure, call, Some(on_drop), core::ptr::null_mut())
            };
            (closure, made)
        };
        let mut stale = 0u8;
        let mut storage = [0u8; 8];
        // SAFETY: every pointer is null or a local the call may write; no session is named.
        unsafe {
            let mut this = zext_owned_replay_subscriber_t {
                handle: core::ptr::addr_of_mut!(stale).cast::<c_void>(),
            };
            let options = zext_replay_subscriber_options_t::default();
            let (mut first, made) = closure(true);
            assert_eq!(made, Z_OK);
            assert_eq!(
                zext_replay_subscriber_new_in(
                    &mut this,
                    storage.as_mut_ptr().cast(),
                    storage.len(),
                    core::ptr::null(),
                    core::ptr::null(),
                    c"/@sidecar".as_ptr(),
                    core::ptr::null_mut(),
                    zext_closure_replay_sample_move(&mut first),
                    &options
                ),
                Z_ERR_NULL,
                "no receiver"
            );
            assert!(!zext_internal_replay_subscriber_check(&this));
            assert!(!zext_internal_closure_replay_sample_check(&first), "taken");
            assert_eq!(DROPS.load(Ordering::SeqCst), 1);
            let (mut second, _) = closure(true);
            assert_eq!(
                zext_replay_subscriber_new_in(
                    core::ptr::null_mut(),
                    storage.as_mut_ptr().cast(),
                    storage.len(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    zext_closure_replay_sample_move(&mut second),
                    core::ptr::null()
                ),
                Z_ERR_NULL,
                "nothing to write"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 2);
            let (mut empty, _) = closure(false);
            assert_eq!(
                zext_replay_subscriber_new_in(
                    &mut this,
                    storage.as_mut_ptr().cast(),
                    storage.len(),
                    core::ptr::null(),
                    core::ptr::null(),
                    c"/@sidecar".as_ptr(),
                    core::ptr::null_mut(),
                    zext_closure_replay_sample_move(&mut empty),
                    &options
                ),
                Z_ERR_NULL,
                "a closure of no call"
            );
            assert!(!zext_internal_closure_replay_sample_check(&empty));
            assert_eq!(
                zext_replay_subscriber_new_in(
                    &mut this,
                    storage.as_mut_ptr().cast(),
                    storage.len(),
                    core::ptr::null(),
                    core::ptr::null(),
                    c"/@sidecar".as_ptr(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    &options
                ),
                Z_ERR_NULL,
                "no closure"
            );
            let after_refusals = DROPS.load(Ordering::SeqCst);
            let mut phase = u8::MAX;
            assert_eq!(
                zext_replay_subscriber_get_phase(zext_replay_subscriber_loan(&this), &mut phase),
                Z_ERR_NULL
            );
            assert_eq!(phase, 0);
            assert_eq!(
                zext_replay_subscriber_get_phase(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_replay_subscriber_poll(zext_replay_subscriber_loan(&this)),
                Z_ERR_NULL
            );
            zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut this));
            zext_replay_subscriber_drop(core::ptr::null_mut());
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                after_refusals,
                "a gravestone drops nothing"
            );
        }
    }
}
