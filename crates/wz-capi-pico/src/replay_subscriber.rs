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
//! suffixed key, by a node it names. It is asked once, by a get on the suffixed key: addressed to
//! that node when the session's `targeted-query` policy admits it, otherwise asked of every node
//! that answers the key, whose replies the judge has passed are dropped as duplicates or stale. A
//! get asks for every reply, unconsolidated, and ends at the latest after the round deadline. A
//! publisher whose queryable a link already held when the subscriber was made appears all the
//! same: the declaration watch tells what each peer holds first, so the subscriber may be made
//! before or after the links to its publishers come up.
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
//! Milliseconds in 32 bits that wrap: the program's clock, given in the options, or the library's
//! monotonic clock from the creation when it gives none. The deadlines are judged by
//! `zext_replay_subscriber_poll`, which the program calls on its own cadence; the judge is
//! handed the same reading as the time a sample arrived.
//!
//! # Threads
//!
//! The callbacks the session hands samples, replies and declarations to take the subscriber's
//! lock, and the program's callback runs inside it, on that thread or on the one that polls, so it
//! is called for one sample at a time in the order the judge saw them, and must not call a door of
//! its own subscriber. The sample and the frame it points to are valid only for the call.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};
use core::mem::ManuallyDrop;
// The library's clock for the replay's deadlines: the host's monotonic one, with `std` or without.
use wz_host_sync::Instant;

use wz_app_frame::e2e_receiver::Receiver;
use wz_app_frame::replay_admission::{admit, Admission};
use wz_app_frame::replay_pieces::{Joined, PieceJoiner};
use wz_session_core::limit_binding::Quota;
use wz_session_core::policy::ReplayReplyShape;
use wz_session_core::replay_subscriber::{
    CreateRefused, Deadlines, LiveFate, Phase, PublisherSlot, ReplaySubscriber, ReplyFate,
};
use wz_session_core::session_zid::ZID_MAX;

use crate::abi::{z_loaned_bytes_t, z_loaned_keyexpr_t, z_view_keyexpr_t};
use crate::decl_watch::{
    zext_decl_event_t, zext_decl_watch_declare, zext_decl_watch_drop, zext_owned_decl_watch_t,
    ZEXT_DECL_DECLARED, ZEXT_DECL_LOST, ZEXT_DECL_QUERYABLE, ZEXT_DECL_UNDECLARED,
};
use crate::e2e::{
    bytes_arg, keyexpr_text, locked, session_facts, unlocked, utf8_arg, Mutex, ReplayPolicies,
};
use crate::e2e_receiver::{to_c, zext_e2e_verdict_t, zext_moved_e2e_receiver_t};
use crate::ext_interface::{zext_interface_bytes_view, zext_interface_run_in_callback};
use crate::ffi::{catch, guard_val, guarded, SendPtr};
use crate::get::{
    z_closure_reply, z_closure_reply_move, z_get, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_owned_closure_reply_t, z_reply_is_ok, z_reply_ok,
    Z_CONSOLIDATION_MODE_NONE, Z_QUERY_TARGET_ALL,
};
use crate::get_to_peer::zext_get_to_peer;
use crate::keyexpr::{z_view_keyexpr_from_substr, z_view_keyexpr_loan};
use crate::pubsub::{
    z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_loaned_sample_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_sample_payload, z_subscriber_move,
    z_undeclare_subscriber,
};
use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_INVALID, Z_ERR_NULL,
    Z_ERR_SESSION_CLOSED, Z_OK,
};
use crate::session::z_loaned_session_t;
use crate::sized::{Out, SizedOut};
use crate::zid::{z_id_t, Z_ID_SIZE};

// The peer a get is addressed to is the zenoh id the watch named, in the layout of `z_id_t`.
const _: () = assert!(Z_ID_SIZE == ZID_MAX);

/// No publisher has appeared yet.
pub const ZEXT_REPLAY_ROUND_IDLE: u8 = 0;
/// A round's queries are out and no reply has come yet.
pub const ZEXT_REPLAY_ROUND_ASKING: u8 = 1;
/// At least one reply of the round came.
pub const ZEXT_REPLAY_ROUND_ANSWERING: u8 = 2;
/// A deadline passed, or the held samples filled their store, before the round was over.
pub const ZEXT_REPLAY_ROUND_ABANDONED: u8 = 3;
/// The round is over, or no publisher appeared before the round deadline.
pub const ZEXT_REPLAY_ROUND_LIVE: u8 = 4;
/// What `zext_replay_subscriber_phase` answers for a null subscriber or the gravestone.
pub const ZEXT_REPLAY_NO_SUBSCRIBER: u8 = 255;

/// One row of the program's table of publishers: four 64-bit words the subscriber owns.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_replay_publisher_slot_t {
    _opaque: [u64; 4],
}

// The C header sizes the table by this type, and the subscriber writes `PublisherSlot` into it.
const _: () = assert!(
    core::mem::size_of::<zext_replay_publisher_slot_t>() == core::mem::size_of::<PublisherSlot>()
        && core::mem::align_of::<zext_replay_publisher_slot_t>()
            == core::mem::align_of::<PublisherSlot>()
);

/// The program's clock: writes the milliseconds of a monotonic source, in 32 bits that wrap, and
/// returns 0, or returns anything else when it cannot say what time it is.
pub type zext_replay_clock_fn = unsafe extern "C" fn(context: *mut c_void, now_ms: *mut u32) -> i8;

/// One sample handed to the program. 136 bytes on a 64-bit target. `struct_size` states the bytes
/// the library filled, so a program built against a later struct reads a field only when it lies
/// under it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_replay_sample_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// The frame as it arrived, valid only for the call.
    pub frame: *const u8,
    /// Its length.
    pub len: usize,
    /// The judge's verdict; zero but its `struct_size` when `judged` is 0.
    pub verdict: zext_e2e_verdict_t,
    /// 1 for a reply of a replay, 0 for a live sample.
    pub from_replay: u8,
    /// 1 when the judge judged it; 0 when the stream the subscriber was made with is not one the
    /// receiver judges in.
    pub judged: u8,
    /// How many bytes of `zid` name the publisher a reply came from; 0 for a live sample.
    pub zid_len: u8,
    pub reserved: u8,
    /// That publisher's zenoh id, zero past `zid_len`.
    pub zid: [u8; ZID_MAX],
}

/// What the subscriber hands each sample to, with the program's context.
pub type zext_replay_deliver_fn =
    unsafe extern "C" fn(context: *mut c_void, sample: *const zext_replay_sample_t);

/// What runs once when the subscriber lets go of the program's context.
pub type zext_replay_drop_fn = unsafe extern "C" fn(context: *mut c_void);

/// How a subscriber is made.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_replay_subscriber_options_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_options`).
    pub struct_size: usize,
    /// The program's table of publishers, `slot_count` rows, owned by the subscriber while it
    /// lives; at least one row.
    pub slots: *mut zext_replay_publisher_slot_t,
    pub slot_count: usize,
    /// Under `hold-back`, the program's store of held live samples, `held_len` bytes cut into
    /// cells of 4 + `held_cell` bytes, owned by the subscriber while it lives; not read under
    /// `deliver`, and may be null with 0.
    pub held: *mut u8,
    pub held_len: usize,
    /// The longest live sample a held cell keeps.
    pub held_cell: usize,
    /// The depth of the publishers' rings: a reply behind the judge's baseline by less is stale.
    pub depth: usize,
    /// The most queries in flight at once, 0 for no bound of the program's own; never above the
    /// querier's own bound, `QUERIER_MAX_PENDING_QUERIES` (itself 0 for none, upstream's).
    pub max_in_flight: usize,
    /// The receiver's stream every sample is judged in (0 under sender keying).
    pub stream: usize,
    /// How long a round waits for its next reply, and how long it lasts at most, in
    /// milliseconds; each 1 to 2147483647. No default: they are the deployment's.
    pub progress_ms: u32,
    pub round_ms: u32,
    /// The program's clock, or null for the library's monotonic clock.
    pub clock: Option<zext_replay_clock_fn>,
    pub clock_context: *mut c_void,
    /// Under `replay-reply-shape = segmented`, the segment profile the pieces are cut by
    /// (NUL-terminated JSON, BORROWED for the call); not read under `frame-per-sample`.
    pub segment_profile: *const c_char,
}

impl Default for zext_replay_subscriber_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            slots: core::ptr::null_mut(),
            slot_count: 0,
            held: core::ptr::null_mut(),
            held_len: 0,
            held_cell: 0,
            depth: 1,
            max_in_flight: 0,
            stream: 0,
            progress_ms: 0,
            round_ms: 0,
            clock: None,
            clock_context: core::ptr::null_mut(),
            segment_profile: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct (no table, no
// clock), which the door refuses or reads as it reads a program's.
unsafe impl crate::sized_in::SizedIn for zext_replay_subscriber_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a subscriber counted, written into a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_replay_subscriber_counts_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Replies of an abandoned round's query, dropped.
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
    /// Rounds abandoned.
    pub abandoned: u64,
    /// Under `segmented`, frames given up with a piece missing.
    pub frames_given_up: u64,
    /// Under `segmented`, payloads that joined nothing: not a piece, a wrong CRC, no place.
    pub unjoined_pieces: u64,
    /// Declarations of the publishers' queryables the session's watch lost
    /// (`ZEXT_DECL_LOST`): when not zero, the rounds may miss a publisher that appeared, or
    /// wait on one that went, until the subscriber is made again. Added in minor version 3, so a
    /// struct of an older program ends before it.
    pub declarations_lost: u64,
}

impl Default for zext_replay_subscriber_counts_t {
    /// Nothing counted, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            late_replies: 0,
            unknown_replies: 0,
            duplicates: 0,
            stale: 0,
            held: 0,
            table_full: 0,
            abandoned: 0,
            frames_given_up: 0,
            unjoined_pieces: 0,
            declarations_lost: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_replay_subscriber_counts_t {
    const BASE: usize = core::mem::offset_of!(Self, declarations_lost);
}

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

struct Clock {
    read: Option<zext_replay_clock_fn>,
    context: SendPtr,
    origin: Instant,
}

impl Clock {
    fn now(&self) -> Option<u32> {
        match self.read {
            // Milliseconds since the creation, in the 32 bits the round compares: the truncation
            // is the wrap it is written to survive.
            None => Some(self.origin.elapsed().as_millis() as u32),
            Some(read) => {
                let mut now = 0u32;
                // SAFETY: the program gave this clock and its context for the subscriber's life.
                (unsafe { read(self.context.0, &mut now) } == 0).then_some(now)
            }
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
    receiver: Receiver,
    stream: usize,
    depth: usize,
    clock: Clock,
    deliver: zext_replay_deliver_fn,
    context: SendPtr,
    /// Room for one held sample, as it is released.
    released: Vec<u8>,
    dropped: Dropped,
    /// Under `segmented`, the joining of the pieces; `None` under `frame-per-sample`.
    joiner: Option<PieceJoiner>,
    /// The number the next query's replies are joined under, a stream of their own.
    next_request: u64,
}

/// A publisher to ask: its row, its zenoh id padded as `z_id_t` lays it out, and the number its
/// query's replies are joined under.
struct Ask {
    slot: usize,
    zid: [u8; ZID_MAX],
    request: u64,
}

/// What the session's callbacks and the doors share.
struct Shared {
    state: Mutex<State>,
    /// The session the subscriber was made on, as its loan reads.
    session: z_loaned_session_t,
    /// The key the publishers' replay queryables are declared on: the key and the suffix.
    replay_key: String,
    /// How long a get lives at most: the round deadline.
    get_timeout_ms: u64,
}

// SAFETY: the session's words are the handle of a session the program keeps open while the
// subscriber lives, and the doors called through them are pico's, which any thread may call; the
// rest is behind the lock, and the program's context and clock are handed over for exactly that.
unsafe impl Send for Shared {}
// SAFETY: as for `Send`: nothing but the session's words, the key and the timeout, which no door
// writes, is read without the lock.
unsafe impl Sync for Shared {}

/// Behind a handle: the shared state, the subscriber and the watch, and the program's drop.
struct Handle {
    shared: Arc<Shared>,
    subscriber: z_owned_subscriber_t,
    watch: zext_owned_decl_watch_t,
    drop: Option<zext_replay_drop_fn>,
    context: SendPtr,
}

/// The context of one get's reply closure.
struct ReplyContext {
    shared: Arc<Shared>,
    slot: usize,
    request: u64,
}

/// One sample on its way to the program's callback.
struct Handing<'a> {
    deliver: zext_replay_deliver_fn,
    context: *mut c_void,
    sample: &'a zext_replay_sample_t,
}

/// Hand a sample to the program's callback; the extension interface runs it.
///
/// # Safety
/// `handing` points at a live `Handing`.
unsafe extern "C" fn hand_over(handing: *mut c_void) {
    let handing = &*handing.cast_const().cast::<Handing<'_>>();
    // SAFETY: the program's callback, called as its declaration says, with a sample that
    // outlives the call.
    let _ = catch(|| (handing.deliver)(handing.context, handing.sample));
}

/// The bytes of a payload the session hands over, in place, for the call; `None` for no payload.
///
/// # Safety
/// `payload` is null or a loaned payload of this library.
unsafe fn payload_bytes<'a>(payload: *const z_loaned_bytes_t) -> Option<&'a [u8]> {
    let mut data = core::ptr::null();
    let mut len = 0usize;
    if zext_interface_bytes_view(payload, &mut data, &mut len) != Z_OK {
        return None;
    }
    Some(bytes_arg(data, len))
}

impl State {
    /// Judge `frame` and hand it to the program: a reply when `from` names its publisher.
    fn hand_on(&mut self, frame: &[u8], from: Option<&[u8]>, now: Option<u32>) {
        let now_ms = u64::from(now.unwrap_or(0));
        let (verdict, judged) = match self.receiver.receive(self.stream, frame, now_ms) {
            Ok(verdict) => (to_c(&verdict), 1),
            Err(_) => (zext_e2e_verdict_t::default(), 0),
        };
        let mut sample = zext_replay_sample_t {
            struct_size: core::mem::size_of::<zext_replay_sample_t>(),
            frame: frame.as_ptr(),
            len: frame.len(),
            verdict,
            from_replay: u8::from(from.is_some()),
            judged,
            zid_len: 0,
            reserved: 0,
            zid: [0; ZID_MAX],
        };
        if let Some(zid) = from {
            for (to, byte) in sample.zid.iter_mut().zip(zid) {
                *to = *byte;
            }
            // A row's zenoh id is at most `ZID_MAX` bytes.
            sample.zid_len = zid.len() as u8;
        }
        let handing = Handing {
            deliver: self.deliver,
            context: self.context.0,
            sample: &sample,
        };
        // The program's callback runs as one of the core's, so a door of the core it calls does
        // not wait for the callback that is calling it.
        // SAFETY: `hand_over` reads the handing only during the call, which it outlives.
        unsafe {
            zext_interface_run_in_callback(
                Some(hand_over),
                core::ptr::addr_of!(handing).cast_mut().cast::<c_void>(),
            );
        }
    }

    /// Hand on, in arrival order, every held sample the round has released.
    fn release(&mut self, now: Option<u32>) {
        loop {
            let Some(round) = self.round.as_mut() else {
                return;
            };
            let Some(len) = round.pop_released(&mut self.released) else {
                return;
            };
            let frame = self.released.get(..len).unwrap_or_default().to_vec();
            self.hand_on(&frame, None, now);
        }
    }

    /// The zenoh id of the publisher a row holds, padded as `z_id_t` lays it out, and its length;
    /// `None` for a free row.
    fn zid_of(&self, slot: usize) -> Option<([u8; ZID_MAX], usize)> {
        let zid = self.round.as_ref()?.zid(slot);
        if zid.is_empty() {
            return None;
        }
        let mut padded = [0u8; ZID_MAX];
        for (to, from) in padded.iter_mut().zip(zid) {
            *to = *from;
        }
        Some((padded, zid.len()))
    }

    /// The publisher a row holds, as a get addresses it, under the next query number; `None` for
    /// a free row.
    fn ask_of(&mut self, slot: usize) -> Option<Ask> {
        let (zid, _) = self.zid_of(slot)?;
        let request = self.next_request;
        self.next_request = self.next_request.wrapping_add(1);
        Some(Ask { slot, zid, request })
    }

    /// The frame a payload makes: the payload itself under `frame-per-sample`; under `segmented`
    /// the whole frame on the piece that completes one, and `None` for any other piece.
    fn join(&mut self, request: Option<u64>, payload: &[u8]) -> Option<Joining> {
        let Some(joiner) = self.joiner.as_mut() else {
            return Some(Joining::Payload);
        };
        let joined = match request {
            Some(request) => joiner.reply(request, payload),
            None => joiner.live(payload),
        };
        match joined {
            Joined::Frame(frame) => Some(Joining::Frame(frame.to_vec())),
            Joined::Pending | Joined::Unjoined => None,
        }
    }
}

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
            state.hand_on(frame, None, now);
        }
    }

    /// A reply of the query `request` of row `slot` arrived.
    fn reply(&self, slot: usize, request: u64, payload: &[u8]) {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        let Some(round) = state.round.as_mut() else {
            return;
        };
        if round.reply(slot, now) == ReplyFate::Late {
            return;
        }
        let Some((zid, zid_len)) = state.zid_of(slot) else {
            return;
        };
        let Some(joining) = state.join(Some(request), payload) else {
            return;
        };
        let frame = joining.bytes(payload);
        match admit(&state.receiver, state.stream, frame, state.depth) {
            Admission::Duplicate => {
                state.dropped.duplicates = state.dropped.duplicates.saturating_add(1);
            }
            Admission::Stale => state.dropped.stale = state.dropped.stale.saturating_add(1),
            Admission::Judge => state.hand_on(frame, zid.get(..zid_len), now),
        }
    }

    /// The query `request` of row `slot` ended; the next publisher to ask, if one waits.
    fn query_ended(&self, slot: usize, request: u64) -> Option<Ask> {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        if let Some(joiner) = state.joiner.as_mut() {
            joiner.close(request);
        }
        let next = state.round.as_mut()?.query_ended(slot, now);
        state.release(now);
        next.and_then(|slot| state.ask_of(slot))
    }

    /// A queryable was declared on the replay key by `zid` under `declaration`; the publisher to
    /// ask, if it is to be asked now.
    fn appeared(&self, zid: &[u8], declaration: u64) -> Option<Ask> {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        let slot = state
            .round
            .as_mut()?
            .appeared(zid, declaration, now)
            .ok()
            .flatten()?;
        state.ask_of(slot)
    }

    /// The queryable `zid` declared under `declaration` was undeclared.
    fn gone(&self, zid: &[u8], declaration: u64) {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        if let Some(round) = state.round.as_mut() {
            round.gone(zid, declaration, now);
            state.release(now);
        }
    }

    /// The watch lost `count` declarations: the rounds' picture of the publishers may be stale,
    /// which the counts tell the program.
    fn lost(&self, count: u64) {
        let mut guard = locked(&self.state);
        let dropped = &mut guard.dropped;
        dropped.declarations_lost = dropped.declarations_lost.saturating_add(count);
    }

    /// Look at the deadlines now, and hand on what a round that ended released.
    fn poll(&self) {
        let mut guard = locked(&self.state);
        let state = &mut *guard;
        let now = state.clock.now();
        if let Some(round) = state.round.as_mut() {
            round.poll(now);
            state.release(now);
        }
    }
}

/// Ask the publisher `ask` names, by a get on the replay key; its reply closure tells the
/// subscriber of each reply and of the end. Called with no lock of the subscriber held: a get the
/// session cannot send ends inside this call.
///
/// # Safety
/// `shared.session` is a session the program keeps open while the subscriber lives.
unsafe fn ask(shared: &Arc<Shared>, ask: Ask) {
    let context = Box::into_raw(Box::new(ReplyContext {
        shared: Arc::clone(shared),
        slot: ask.slot,
        request: ask.request,
    }))
    .cast::<c_void>();
    let mut view: z_view_keyexpr_t = core::mem::zeroed();
    let key = &shared.replay_key;
    if z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast::<c_char>(), key.len()) != Z_OK {
        // The key was checked when the subscriber was made; a query that cannot be asked is over.
        on_reply_drop(context);
        return;
    }
    let mut callback: z_owned_closure_reply_t = core::mem::zeroed();
    // The closure door refuses only a null closure.
    z_closure_reply(&mut callback, Some(on_reply), Some(on_reply_drop), context);
    let mut options: z_get_options_t = core::mem::zeroed();
    z_get_options_default(&mut options);
    options.target = Z_QUERY_TARGET_ALL;
    options.consolidation.mode = Z_CONSOLIDATION_MODE_NONE;
    options.timeout_ms = shared.get_timeout_ms;
    let targeted = session_facts(&shared.session).is_ok_and(|facts| facts.targeted_query != 0);
    // The callback is consumed on every path: a get refused or never sent runs its drop, which
    // ends the query.
    let _ = if targeted {
        let peer = z_id_t { id: ask.zid };
        zext_get_to_peer(
            &shared.session,
            z_view_keyexpr_loan(&view),
            core::ptr::null(),
            z_closure_reply_move(&mut callback),
            &mut options,
            &peer,
        )
    } else {
        z_get(
            &shared.session,
            z_view_keyexpr_loan(&view),
            core::ptr::null(),
            z_closure_reply_move(&mut callback),
            &mut options,
        )
    };
}

/// A get's reply: a sample of the publisher's ring.
unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let reply_context = &*context.cast_const().cast::<ReplyContext>();
    let _ = catch(|| {
        if !z_reply_is_ok(reply) {
            return;
        }
        let Some(payload) = payload_bytes(z_sample_payload(z_reply_ok(reply))) else {
            return;
        };
        reply_context
            .shared
            .reply(reply_context.slot, reply_context.request, payload);
    });
}

/// A get is over: tell the round, and ask the publisher that waited for its room.
unsafe extern "C" fn on_reply_drop(context: *mut c_void) {
    let reply_context = Box::from_raw(context.cast::<ReplyContext>());
    let _ = catch(|| {
        if let Some(next) = reply_context
            .shared
            .query_ended(reply_context.slot, reply_context.request)
        {
            ask(&reply_context.shared, next);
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
    drop(Arc::from_raw(context.cast_const().cast::<Shared>()));
}

/// What an event of the watch means to the subscriber.
#[derive(Debug, PartialEq, Eq)]
enum Heard<'a> {
    /// A queryable on the replay key, declared by the zenoh id under the declaration.
    Appeared(&'a [u8], u64),
    /// The queryable the zenoh id declared under the declaration, retracted.
    Gone(&'a [u8], u64),
    /// Declarations the watch lost, this many.
    Lost(u64),
    /// Nothing the subscriber watches for.
    Nothing,
}

/// What `event` means to a subscriber whose publishers declare their queryables on `replay_key`.
///
/// # Safety
/// The key of a `ZEXT_DECL_DECLARED` is null or `keyexpr_len` readable bytes.
unsafe fn heard<'a>(event: &'a zext_decl_event_t, replay_key: &[u8]) -> Heard<'a> {
    let zid = event
        .zid
        .get(..usize::from(event.zid_len).min(ZID_MAX))
        .unwrap_or_default();
    match event.kind {
        ZEXT_DECL_DECLARED => {
            if event.keyexpr.is_null() {
                return Heard::Nothing;
            }
            let key = core::slice::from_raw_parts(event.keyexpr.cast::<u8>(), event.keyexpr_len);
            if key == replay_key {
                Heard::Appeared(zid, event.id)
            } else {
                Heard::Nothing
            }
        }
        ZEXT_DECL_UNDECLARED => Heard::Gone(zid, event.id),
        ZEXT_DECL_LOST => Heard::Lost(event.id),
        _ => Heard::Nothing,
    }
}

/// A declaration the watch was told: a replay queryable appearing or leaving, or what it lost.
unsafe extern "C" fn on_declaration(context: *mut c_void, event: *const zext_decl_event_t) {
    // The watch holds the share; this borrows it, to hand a clone to a get.
    let shared = ManuallyDrop::new(Arc::from_raw(context.cast_const().cast::<Shared>()));
    let _ = catch(|| match heard(&*event, shared.replay_key.as_bytes()) {
        Heard::Appeared(zid, declaration) => {
            if let Some(next) = shared.appeared(zid, declaration) {
                ask(&shared, next);
            }
        }
        Heard::Gone(zid, declaration) => shared.gone(zid, declaration),
        Heard::Lost(count) => shared.lost(count),
        Heard::Nothing => {}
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
fn phase_code(phase: Phase) -> u8 {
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

/// Take the receiver a moved handle holds, and leave its gravestone.
///
/// # Safety
/// `receiver` is null or a moved receiver of this library.
unsafe fn take_receiver(receiver: *mut zext_moved_e2e_receiver_t) -> Option<Receiver> {
    if receiver.is_null() {
        return None;
    }
    let raw = core::mem::replace(&mut (*receiver)._this.handle, core::ptr::null_mut());
    if raw.is_null() {
        return None;
    }
    let held: Mutex<Receiver> = *Box::from_raw(raw.cast::<Mutex<Receiver>>());
    Some(unlocked(held))
}

/// Fill in the default subscriber options: no storage, a depth of 1, the querier's bound, stream
/// 0, the library's clock, and no deadlines (the program states them).
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::sized_options::write_default`).
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_options_default(
    this_: *mut zext_replay_subscriber_options_t,
) {
    crate::sized_options::write_default(this_, &zext_replay_subscriber_options_t::default());
}

/// A replay subscriber of `keyexpr` on `session`: it subscribes to the key, watches for the
/// publishers' queryables on the key followed by `suffix` (the program's data, NUL-terminated,
/// appended as it is), asks each as it appears, and hands every sample to `deliver` with
/// `context`, judged by `receiver`, which it takes. The session's policies are read once, here.
///
/// The library takes `receiver` and `context` on every path: on a refusal the receiver is dropped
/// and `drop(context)` runs (when `drop` is not null) before this returns, and `this_` holds the
/// gravestone. Returns `Z_ERR_NULL` for a null `this_`, session, keyexpr, suffix, receiver
/// (or its gravestone), options, slot table or `deliver`, or a null store under `hold-back`;
/// `Z_ERR_SESSION_CLOSED` for a closed session; `Z_EINVAL` for a suffix that is not UTF-8, no
/// slot, a deadline of 0 or past 2147483647, a depth of 0, a hold-back store with no room for one
/// cell, a cell past 2^32 - 1, or a segment profile that is not UTF-8; `Z_ERR_INVALID` for a
/// suffixed key that is not a key expression; under `replay-reply-shape = segmented`, `Z_ERR_NULL`
/// for no segment profile and `_Z_ERR_CONFIG_INVALID_VALUE` for one refused;
/// `ZEXT_ERR_UNSUPPORTED` for a session whose replay policy has a value this door does not know
/// (a core of a later extension interface); otherwise what declaring the subscriber or the watch
/// answers.
///
/// # Safety
/// `this_` is writable; `session` and `keyexpr` are null or loans of this library, the session
/// kept open until the subscriber is dropped; `suffix` is null or a NUL-terminated C string;
/// `receiver` is null or a moved receiver; `options` is null or valid, its storage writable for
/// the lengths it states and left to the subscriber until it is dropped, its clock safe to call
/// with its context from any thread; `deliver` and `drop` are safe to call with `context` as the
/// module doc says.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_replay_subscriber_new(
    this_: *mut zext_owned_replay_subscriber_t,
    session: *const z_loaned_session_t,
    keyexpr: *const z_loaned_keyexpr_t,
    suffix: *const c_char,
    receiver: *mut zext_moved_e2e_receiver_t,
    options: *const zext_replay_subscriber_options_t,
    deliver: Option<zext_replay_deliver_fn>,
    drop: Option<zext_replay_drop_fn>,
    context: *mut c_void,
) -> ZResult {
    guarded(|| {
        let receiver = take_receiver(receiver);
        let refuse = |code: ZResult| {
            if let Some(drop) = drop {
                drop(context);
            }
            code
        };
        if this_.is_null() {
            return refuse(Z_ERR_NULL);
        }
        *this_ = zext_owned_replay_subscriber_t::null_value();
        let Some(receiver) = receiver else {
            return refuse(Z_ERR_NULL);
        };
        let Some(deliver) = deliver else {
            return refuse(Z_ERR_NULL);
        };
        if keyexpr.is_null() || suffix.is_null() || options.is_null() {
            return refuse(Z_ERR_NULL);
        }
        let facts = match session_facts(session) {
            Ok(facts) => facts,
            Err(code) => return refuse(code),
        };
        if facts.closed != 0 {
            return refuse(Z_ERR_SESSION_CLOSED);
        }
        let Some(policy) = ReplayPolicies::of(&facts) else {
            return refuse(ZEXT_ERR_UNSUPPORTED);
        };
        let (Some(key), Some(suffix)) = (keyexpr_text(keyexpr), utf8_arg(suffix)) else {
            return refuse(Z_EINVAL);
        };
        let replay_key = format!("{key}{suffix}");
        if wz_session_core::keyexpr_canon::outbound_key_gate(&replay_key).is_err() {
            return refuse(Z_ERR_INVALID);
        }
        let options = match crate::sized_in::read_in(options) {
            Ok(options) => options,
            Err(code) => return refuse(code),
        };
        let joiner = match policy.reply_shape {
            ReplayReplyShape::FramePerSample => None,
            ReplayReplyShape::Segmented => {
                if options.segment_profile.is_null() {
                    return refuse(Z_ERR_NULL);
                }
                let Some(profile) = utf8_arg(options.segment_profile) else {
                    return refuse(Z_EINVAL);
                };
                match PieceJoiner::new(profile, key) {
                    Ok(joiner) => Some(joiner),
                    Err(_) => return refuse(Z_ERR_CONFIG_INVALID_VALUE),
                }
            }
        };
        if options.slots.is_null() {
            return refuse(Z_ERR_NULL);
        }
        if options.slot_count == 0 || options.depth == 0 {
            return refuse(Z_EINVAL);
        }
        let live = policy.live_before_answer;
        let held: &'static mut [u8] = match live {
            wz_session_core::policy::ReplayLiveBeforeAnswer::Deliver => &mut [],
            wz_session_core::policy::ReplayLiveBeforeAnswer::HoldBack => {
                if options.held.is_null() {
                    return refuse(Z_ERR_NULL);
                }
                core::slice::from_raw_parts_mut(options.held, options.held_len)
            }
        };
        // Both are counts of the C interface, `0` for no bound, read as quotas here and nowhere
        // else; the subscriber is bound by the tighter of the two.
        let quota = quota_of_count(options.max_in_flight)
            .tighter(quota_of_count(facts.querier_max_pending_queries));
        let clock = Clock {
            read: options.clock,
            context: SendPtr(options.clock_context),
            origin: Instant::now(),
        };
        let rows = options.slots.cast::<PublisherSlot>();
        for row in 0..options.slot_count {
            rows.add(row).write(PublisherSlot::EMPTY);
        }
        let table: &'static mut [PublisherSlot] =
            core::slice::from_raw_parts_mut(rows, options.slot_count);
        let deadlines = Deadlines {
            progress: options.progress_ms,
            round: options.round_ms,
        };
        let round = match ReplaySubscriber::new(
            table,
            held,
            options.held_cell,
            deadlines,
            quota,
            live,
            clock.now(),
        ) {
            Ok(round) => round,
            Err(why) => return refuse(create_code(why)),
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                round: Some(round),
                receiver,
                stream: options.stream,
                depth: options.depth,
                clock,
                deliver,
                context: SendPtr(context),
                released: vec![0u8; options.held_cell],
                dropped: Dropped::default(),
                joiner,
                next_request: 0,
            }),
            // The loan's words, copied as a C program copies the struct its header declares.
            session: core::ptr::read(session),
            replay_key,
            get_timeout_ms: u64::from(options.round_ms),
        });

        let mut view: z_view_keyexpr_t = core::mem::zeroed();
        let made = z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast::<c_char>(), key.len());
        if made != Z_OK {
            return refuse(made);
        }
        let mut sample_closure: z_owned_closure_sample_t = core::mem::zeroed();
        // The closure door refuses only a null closure.
        z_closure_sample(
            &mut sample_closure,
            Some(on_sample),
            Some(on_share_drop),
            Arc::into_raw(Arc::clone(&shared))
                .cast_mut()
                .cast::<c_void>(),
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        let declared = z_declare_subscriber(
            &shared.session,
            &mut subscriber,
            z_view_keyexpr_loan(&view),
            z_closure_sample_move(&mut sample_closure),
            core::ptr::null(),
        );
        if declared != Z_OK {
            close(&mut locked(&shared.state));
            return refuse(declared);
        }
        let mut watch = zext_owned_decl_watch_t {
            _val: core::ptr::null_mut(),
        };
        let watched = zext_decl_watch_declare(
            &shared.session,
            &mut watch,
            ZEXT_DECL_QUERYABLE,
            Some(on_declaration),
            Some(on_share_drop),
            Arc::into_raw(Arc::clone(&shared))
                .cast_mut()
                .cast::<c_void>(),
        );
        if watched != Z_OK {
            close(&mut locked(&shared.state));
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            return refuse(watched);
        }
        let handle = Box::new(Handle {
            shared,
            subscriber,
            watch,
            drop,
            context: SendPtr(context),
        });
        (*this_).handle = Box::into_raw(handle).cast::<c_void>();
        Z_OK
    })
}

/// Let go of the program's storage: the round is gone, and a callback that comes after hands
/// nothing on. Called under the state's lock, so no callback is running.
fn close(state: &mut State) {
    state.round = None;
}

/// Look at the deadlines now: a round whose progress or round deadline passed is abandoned, and
/// held samples it releases are handed on, on this thread, before this returns. `Z_ERR_NULL` for
/// a null subscriber or the gravestone.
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
        Z_OK
    })
}

/// Where the round stands: `ZEXT_REPLAY_ROUND_IDLE`, `_ASKING`, `_ANSWERING`, `_ABANDONED` or
/// `_LIVE`, or `ZEXT_REPLAY_NO_SUBSCRIBER` for a null subscriber or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_phase(
    this_: *const zext_loaned_replay_subscriber_t,
) -> u8 {
    guard_val(|| {
        let Some(handle) = handle_of(this_) else {
            return ZEXT_REPLAY_NO_SUBSCRIBER;
        };
        match locked(&handle.shared.state).round.as_ref() {
            Some(round) => phase_code(round.phase()),
            None => ZEXT_REPLAY_NO_SUBSCRIBER,
        }
    })
}

/// What the subscriber counted, written to `out`. `Z_ERR_NULL` for a null subscriber, the
/// gravestone or a null `out`; `Z_EINVAL` for a `struct_size` short of the struct, nothing written
/// then.
///
/// # Safety
/// `this_` is null or a loaned subscriber; `out` is null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_counts(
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
            struct_size: 0,
            late_replies: counts.late_replies,
            unknown_replies: counts.unknown_replies,
            duplicates: state.dropped.duplicates,
            stale: state.dropped.stale,
            held: counts.held,
            table_full: counts.table_full,
            abandoned: counts.abandoned,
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
/// watch and the subscription are undeclared, the program's storage is its own again, and
/// `drop(context)` has run. A get still in flight ends on its own and hands nothing on. A second
/// drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved subscriber.
#[no_mangle]
pub unsafe extern "C" fn zext_replay_subscriber_drop(this_: *mut zext_moved_replay_subscriber_t) {
    let _ = guarded(|| {
        if this_.is_null() {
            return Z_OK;
        }
        let raw = core::mem::replace(&mut (*this_)._this.handle, core::ptr::null_mut());
        if raw.is_null() {
            return Z_OK;
        }
        let mut handle = Box::from_raw(raw.cast::<Handle>());
        close(&mut locked(&handle.shared.state));
        zext_decl_watch_drop(&mut handle.watch);
        z_undeclare_subscriber(z_subscriber_move(&mut handle.subscriber));
        if let Some(drop) = handle.drop {
            drop(handle.context.0);
        }
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_replay_subscriber_null(
    this_: *mut zext_owned_replay_subscriber_t,
) {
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
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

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
            &zext_replay_subscriber_options_t::default(),
            |a, b| {
                (
                    a.struct_size,
                    a.slots,
                    a.slot_count,
                    a.held,
                    a.held_len,
                    a.held_cell,
                    a.depth,
                ) == (
                    b.struct_size,
                    b.slots,
                    b.slot_count,
                    b.held,
                    b.held_len,
                    b.held_cell,
                    b.depth,
                ) && (a.max_in_flight, a.stream, a.progress_ms, a.round_ms)
                    == (b.max_in_flight, b.stream, b.progress_ms, b.round_ms)
                    && a.clock.is_none() == b.clock.is_none()
                    && (a.clock_context, a.segment_profile) == (b.clock_context, b.segment_profile)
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
        use core::mem::{offset_of, size_of};
        assert_eq!(size_of::<zext_e2e_verdict_t>(), 88);
        assert_eq!(size_of::<zext_replay_sample_t>(), 136);
        assert_eq!(offset_of!(zext_replay_sample_t, struct_size), 0);
        assert_eq!(offset_of!(zext_replay_sample_t, verdict), 24);
        assert_eq!(offset_of!(zext_replay_sample_t, from_replay), 112);
        assert_eq!(offset_of!(zext_replay_sample_t, zid), 116);
        assert_eq!(size_of::<zext_replay_publisher_slot_t>(), 32);
    }

    /// The counts are refused, untouched, to a struct a byte short of theirs, before the
    /// subscriber is read. Turned red by a write before the size is read.
    #[test]
    fn counts_short_of_their_struct_are_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_replay_subscriber_counts_t, _>(
            |out| {
                // SAFETY: `out` is a live struct of this build's size; no subscriber is named.
                unsafe { zext_replay_subscriber_counts(core::ptr::null(), out) }
            },
            Z_EINVAL,
        );
    }

    /// A program compiled before `declarations_lost` was added states a struct that ends where
    /// it begins, and is served. Turned red by a base that counts the field added later.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn an_older_counts_struct_ends_before_the_declarations_lost() {
        assert_eq!(<zext_replay_subscriber_counts_t as SizedOut>::BASE, 80);
        assert_eq!(core::mem::size_of::<zext_replay_subscriber_counts_t>(), 88);
    }

    /// What the watch's events mean to the subscriber: a queryable on its key appearing, any
    /// retraction, and a loss with its count; a declaration on another key means nothing.
    /// Turned red by a loss read as nothing.
    #[test]
    fn a_loss_is_heard_with_its_count() {
        let key = b"demo/replay/@r";
        let other = b"demo/other";
        let event = |kind: u8, id: u64, keyexpr: Option<&[u8]>| zext_decl_event_t {
            struct_size: core::mem::size_of::<zext_decl_event_t>(),
            kind,
            entity: ZEXT_DECL_QUERYABLE,
            zid_len: 2,
            reserved: 0,
            id,
            keyexpr: keyexpr.map_or(core::ptr::null(), |key| key.as_ptr().cast()),
            keyexpr_len: keyexpr.map_or(0, <[u8]>::len),
            zid: [7; ZID_MAX],
            phase: 0,
            reserved_tail: [0; 7],
        };
        let declared = event(ZEXT_DECL_DECLARED, 3, Some(key));
        let elsewhere = event(ZEXT_DECL_DECLARED, 4, Some(other));
        let gone = event(ZEXT_DECL_UNDECLARED, 3, None);
        let lost = event(ZEXT_DECL_LOST, 5, None);
        // SAFETY: each key is null or the bytes of a live slice of its length.
        unsafe {
            assert_eq!(heard(&declared, key), Heard::Appeared(&[7, 7], 3));
            assert_eq!(heard(&elsewhere, key), Heard::Nothing);
            assert_eq!(heard(&gone, key), Heard::Gone(&[7, 7], 3));
            assert_eq!(heard(&lost, key), Heard::Lost(5));
        }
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
        assert!(!codes.contains(&ZEXT_REPLAY_NO_SUBSCRIBER));
    }

    /// The doors take the program's context and receiver on every path: each refusal runs its
    /// drop once, before it returns, and leaves the subscriber null.
    #[test]
    fn every_refusal_runs_the_programs_drop_once_and_leaves_the_gravestone() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_sample(_: *mut c_void, _: *const zext_replay_sample_t) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
        let mut stale = 0u8;
        // SAFETY: every pointer is null or a local the call may write; no session is named.
        unsafe {
            let mut this = zext_owned_replay_subscriber_t {
                handle: core::ptr::addr_of_mut!(stale).cast::<c_void>(),
            };
            let options = zext_replay_subscriber_options_t::default();
            assert_eq!(
                zext_replay_subscriber_new(
                    &mut this,
                    core::ptr::null(),
                    core::ptr::null(),
                    c"/@sidecar".as_ptr(),
                    core::ptr::null_mut(),
                    &options,
                    Some(on_sample),
                    Some(on_drop),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL,
                "no receiver"
            );
            assert!(!zext_internal_replay_subscriber_check(&this));
            assert_eq!(DROPS.load(Ordering::SeqCst), 1);
            assert_eq!(
                zext_replay_subscriber_new(
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    None,
                    Some(on_drop),
                    core::ptr::null_mut(),
                ),
                Z_ERR_NULL,
                "nothing to write"
            );
            assert_eq!(DROPS.load(Ordering::SeqCst), 2);
            assert_eq!(
                zext_replay_subscriber_phase(zext_replay_subscriber_loan(&this)),
                ZEXT_REPLAY_NO_SUBSCRIBER
            );
            assert_eq!(
                zext_replay_subscriber_poll(zext_replay_subscriber_loan(&this)),
                Z_ERR_NULL
            );
            zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut this));
            zext_replay_subscriber_drop(core::ptr::null_mut());
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                2,
                "a gravestone drops nothing"
            );
        }
    }

    /// The program's time, which the session's time base and the subscriber's clock read.
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "config-policy",
        feature = "connectivity",
        feature = "peer",
        feature = "time-base"
    ))]
    mod programs_time {
        use core::ffi::c_void;
        use core::sync::atomic::{AtomicU64, Ordering};

        pub(super) unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
            // SAFETY: the test's time, which outlives the session and the subscriber.
            unsafe { &*context.cast_const().cast::<AtomicU64>() }.load(Ordering::SeqCst)
        }

        pub(super) unsafe extern "C" fn now_ms(context: *mut c_void, now_ms: *mut u32) -> i8 {
            // SAFETY: as `now_ns`'s; `now_ms` is the subscriber's out-parameter.
            unsafe {
                *now_ms = u32::try_from(now_ns(context) / 1_000_000).unwrap_or(u32::MAX);
            }
            0
        }
    }

    /// A replay subscriber made on a session driven by the program on a time base of its own, whose
    /// open only began its dial, read, and dropped once the program's time moved on far past the
    /// handshake's deadline and a step ended the session (its one endpoint never answered): the
    /// drop returns, having run the program's `drop(context)` once. The CONTROL is the step's
    /// answer, the session closed. The drop is the program's, on the drive thread; a watchdog ends
    /// the run should it wait for good. Turned red by an undeclare of the subscriber's declaration
    /// watch that reaches only a live session (`CoopEngine::undeclare_decl_watch` reading
    /// `live`), which leaves the watch's callback to the close the program has not made: the drop
    /// waits for it for good, and the watchdog aborts the run.
    #[cfg(all(
        not(feature = "engine-tokio"),
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "config-policy",
        feature = "connectivity",
        feature = "peer",
        feature = "time-base"
    ))]
    #[test]
    fn a_subscriber_dropped_after_a_step_ended_its_session_returns() {
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::time::Duration;

        use crate::config_policy::zext_config_policy;
        use crate::e2e_receiver::{
            zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
            zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
        };
        use crate::keyexpr::z_view_keyexpr_from_str;
        use crate::session::{engine_held, session_handle, z_session_loan};
        use crate::session_step::zext_session_step;
        use crate::sim_world::World;
        use crate::time_base::{
            zext_config_time_base, zext_owned_time_base_t, zext_time_base_advanced,
            zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new,
            zext_time_base_t,
        };

        /// Far past the deadline of the dial's handshake, and of the lease a link would hold.
        const FAR_PAST_THE_DEADLINES_NS: u64 = 24_940 * 1_000_000;
        /// The profile the subscriber's judge reads: a 32-bit CRC, a counter and a length.
        const PROFILE: &core::ffi::CStr = cr#"{
  "name": "replay-lease",
  "fields": [
    {"name": "crc", "bytes": 4},
    {"name": "counter", "bytes": 2},
    {"name": "length", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
          "cover": ["counter", "length", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 60000}
}"#;

        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_sample(_: *mut c_void, _: *const zext_replay_sample_t) {}
        unsafe extern "C" fn on_drop(_: *mut c_void) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }

        let time = Box::new(AtomicU64::new(1_000_000_000));
        let time_context = core::ptr::from_ref(&*time).cast_mut().cast::<c_void>();
        // SAFETY: a zeroed handle is the null one, which the door overwrites; the calls are the
        // test's, their context the time, which outlives the time base.
        let mut time_base: zext_owned_time_base_t = unsafe { core::mem::zeroed() };
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: time_context,
            now_ns: Some(programs_time::now_ns),
            drop: None,
        };
        // SAFETY: as above.
        assert_eq!(unsafe { zext_time_base_new(&mut time_base, &calls) }, Z_OK);

        let world = World::new();
        let listening = world.listening();
        let mut driven = world.driven_with(|config| {
            // SAFETY: the config the world opens the session from, and a live time base.
            unsafe {
                assert_eq!(
                    zext_config_time_base(config, zext_time_base_loan(&time_base)),
                    Z_OK
                );
                for (policy, value) in [
                    (c"targeted-query", c"on"),
                    (c"replay-reply-shape", c"frame-per-sample"),
                    (c"replay-live-before-answer", c"hold-back"),
                ] {
                    let stated = zext_config_policy(config, policy.as_ptr(), value.as_ptr());
                    assert!(
                        stated == Z_OK || stated == Z_ERR_CONFIG_INVALID_VALUE,
                        "{policy:?}: {stated}"
                    );
                }
            }
        });
        // SAFETY: the world's session, whose handle stands while the test holds the node.
        let session = unsafe { z_session_loan(driven.place()) };
        let faces_up = || {
            // SAFETY: as above.
            unsafe { session_handle(session) }.map_or(0, |handle| engine_held(handle).faces_up())
        };
        assert_eq!(faces_up(), 0, "CONTROL: the open only began the dial");

        // SAFETY: a slot is plain words the subscriber writes before it reads them.
        let mut slots: [zext_replay_publisher_slot_t; 2] = unsafe { core::mem::zeroed() };
        let mut held = [0u8; 2 * (4 + 16)];
        let options = zext_replay_subscriber_options_t {
            slots: slots.as_mut_ptr(),
            slot_count: slots.len(),
            held: held.as_mut_ptr(),
            held_len: held.len(),
            held_cell: 16,
            depth: 4,
            progress_ms: 100,
            round_ms: 1000,
            clock: Some(programs_time::now_ms),
            clock_context: time_context,
            ..zext_replay_subscriber_options_t::default()
        };

        // SAFETY: every pointer is a local of this frame or the world's live session; the storage
        // outlives the subscriber, the receiver is moved in.
        let mut this = unsafe {
            let mut receiver_options: zext_e2e_receiver_options_t = core::mem::zeroed();
            receiver_options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
            zext_e2e_receiver_options_default(&mut receiver_options);
            receiver_options.streams = 1;
            let mut receiver: zext_owned_e2e_receiver_t = core::mem::zeroed();
            assert_eq!(
                zext_e2e_receiver_new(
                    &mut receiver,
                    PROFILE.as_ptr(),
                    core::ptr::null(),
                    &receiver_options,
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/replay/lease".as_ptr()),
                Z_OK
            );
            let mut this: zext_owned_replay_subscriber_t = core::mem::zeroed();
            assert_eq!(
                zext_replay_subscriber_new(
                    &mut this,
                    session,
                    z_view_keyexpr_loan(&key),
                    c"/ask".as_ptr(),
                    zext_e2e_receiver_move(&mut receiver),
                    &options,
                    Some(on_sample),
                    Some(on_drop),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
            assert_eq!(
                zext_replay_subscriber_poll(zext_replay_subscriber_loan(&this)),
                Z_OK
            );
            this
        };
        assert_eq!(DROPS.load(Ordering::SeqCst), 0, "CONTROL: made and read");

        time.fetch_add(FAR_PAST_THE_DEADLINES_NS, Ordering::SeqCst);
        // SAFETY: a live time base, and the world's session on its drive thread.
        unsafe {
            assert_eq!(
                zext_time_base_advanced(zext_time_base_loan(&time_base)),
                Z_OK
            );
            assert_eq!(
                zext_session_step(session, 0),
                Z_ERR_SESSION_CLOSED,
                "CONTROL: the step past the handshake's deadline ended the session"
            );
        }

        let (dropped, waited) = channel::<()>();
        let watchdog = std::thread::spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = waited.recv_timeout(Duration::from_secs(60)) {
                std::eprintln!("the replay subscriber's drop waited for good on an ended session");
                std::process::abort();
            }
        });
        // SAFETY: the subscriber this test made, dropped once.
        unsafe { zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut this)) };
        dropped.send(()).expect("the watchdog waits");
        watchdog.join().expect("the watchdog");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the drop ran the program's drop(context) once"
        );
        // SAFETY: the gravestone the drop left.
        assert_eq!(
            unsafe { zext_replay_subscriber_phase(zext_replay_subscriber_loan(&this)) },
            ZEXT_REPLAY_NO_SUBSCRIBER
        );

        let _ = world.close(&mut driven);
        world.end([driven, listening]);
        // SAFETY: the time base the test made, let go of once its sessions are gone.
        unsafe { zext_time_base_drop(zext_time_base_move(&mut time_base)) };
        drop(time);
    }
}
