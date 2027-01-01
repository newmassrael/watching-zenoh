// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one body of the transfer endpoint's doors, which both C ABIs compile: the pico ABI's
//! `zext_transfer_endpoint_*` (and the extension library's, which takes that door file in) and the
//! zenoh-c ABI's `wz_capi_c_transfer_endpoint_*`. Each door module takes this file in by
//! `#[path]` as a child of its own, and its doors are its names, its result codes and its
//! ownership around the functions here.
//!
//! What is the ABI's own the door module gives this file by name: the codes it answers
//! (`super::codes`), the refusal slot (`clear_refusal`, `tell_refusal`, `write_refusal`), the
//! reader and the writer of a struct the program sizes (`read_in`, `Out`), the panic guard (`guarded`), the handle word (`adopt_in`, `behind`, `locked`, `bytes_arg`,
//! `utf8_arg`), the zenoh id (`z_id_t`), the string a refusal is written in (`z_owned_string_t`)
//! and what binds an endpoint to a session (`Bound`, a `Binding`). The types and numbers below
//! carry the pico ABI's C names; the zenoh-c ABI's header gives the same layouts and values its own.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use wz_app_frame::e2e_profile::DocError;
use wz_app_frame::transfer_endpoint::{
    Admission, End, Endpoint, Event, Failure, NewRefused, Node, Offer, Options, Outcome, Parts,
    Put, Receiver, Refusal, SendRefused, Unjudged, Verdict,
};
use wz_app_frame::transfer_message::{AbortReason, Class, OfferResult, To};
use wz_app_frame::transfer_protocol::TransferProtocol;
use wz_host_sync::ThreadsMutexGuard;
use wz_session_core::bounded::heap_rows;
use wz_session_core::byte_cells::zeroed_bytes;
use wz_session_core::try_sentence;

use super::codes::{
    short_storage, ZResult, FULL, INVALID, NOT_FOUND, NO_MEMORY, NULL, OK, REFUSED, UNSUPPORTED,
    WIRE,
};
use super::{
    adopt_in, behind, bytes_arg, clear_refusal, guarded, locked, read_in, tell_refusal, utf8_arg,
    write_refusal, z_id_t, z_owned_string_t, Bound, Out,
};
use crate::option_defaults::{defaults, preset, Defaults};

/// What a message of a transfer is (`zext_transfer_put_t`'s kind).
pub type zext_transfer_class_t = u8;
pub const ZEXT_TRANSFER_CLASS_OFFER: zext_transfer_class_t = 0;
pub const ZEXT_TRANSFER_CLASS_ANSWER: zext_transfer_class_t = 1;
pub const ZEXT_TRANSFER_CLASS_PIECE: zext_transfer_class_t = 2;
pub const ZEXT_TRANSFER_CLASS_END: zext_transfer_class_t = 3;
pub const ZEXT_TRANSFER_CLASS_END_ANSWER: zext_transfer_class_t = 4;
pub const ZEXT_TRANSFER_CLASS_ABORT: zext_transfer_class_t = 5;
pub const ZEXT_TRANSFER_CLASS_ABORT_ANSWER: zext_transfer_class_t = 6;

/// Whom a sample is put to.
pub type zext_transfer_to_t = u8;
/// Whoever subscribes to the channel's key.
pub const ZEXT_TRANSFER_TO_KEY: zext_transfer_to_t = 0;
/// The one node the put names, over the link that reaches it.
pub const ZEXT_TRANSFER_TO_NODE: zext_transfer_to_t = 1;

/// What came of a put.
pub type zext_transfer_put_outcome_t = u8;
/// The session took it.
pub const ZEXT_TRANSFER_PUT_SENT: zext_transfer_put_outcome_t = 0;
/// No link reaches the node it is for.
pub const ZEXT_TRANSFER_PUT_UNREACHABLE: zext_transfer_put_outcome_t = 1;
/// The session could not take it now; it is asked for again after the next poll.
pub const ZEXT_TRANSFER_PUT_LATER: zext_transfer_put_outcome_t = 2;

/// What an event tells.
pub type zext_transfer_endpoint_event_kind_t = u8;
/// No event: what a door that found none leaves.
pub const ZEXT_TRANSFER_EVENT_NONE: zext_transfer_endpoint_event_kind_t = 0;
/// A message was received whole; see the event's `asks`.
pub const ZEXT_TRANSFER_EVENT_RECEIVED: zext_transfer_endpoint_event_kind_t = 1;
/// A message being received never became whole.
pub const ZEXT_TRANSFER_EVENT_FAILED: zext_transfer_endpoint_event_kind_t = 2;
/// A message sent is over for one of its receivers.
pub const ZEXT_TRANSFER_EVENT_RECEIVER_ENDED: zext_transfer_endpoint_event_kind_t = 3;
/// A message sent is over for every receiver, and its bytes are the program's again.
pub const ZEXT_TRANSFER_EVENT_OVER: zext_transfer_endpoint_event_kind_t = 4;
/// A transfer is offered and holds `place`; see the event's `asks`.
pub const ZEXT_TRANSFER_EVENT_OFFERED: zext_transfer_endpoint_event_kind_t = 5;

/// How a receiver of a message sent came out.
pub type zext_transfer_endpoint_end_t = u8;
pub const ZEXT_TRANSFER_END_RELEASED: zext_transfer_endpoint_end_t = 0;
pub const ZEXT_TRANSFER_END_SENT: zext_transfer_endpoint_end_t = 1;
pub const ZEXT_TRANSFER_END_UNCONFIRMED: zext_transfer_endpoint_end_t = 2;
pub const ZEXT_TRANSFER_END_REFUSED: zext_transfer_endpoint_end_t = 3;
pub const ZEXT_TRANSFER_END_UNANSWERED: zext_transfer_endpoint_end_t = 4;
pub const ZEXT_TRANSFER_END_ABORTED: zext_transfer_endpoint_end_t = 5;
pub const ZEXT_TRANSFER_END_GONE: zext_transfer_endpoint_end_t = 6;
pub const ZEXT_TRANSFER_END_CANCELLED: zext_transfer_endpoint_end_t = 7;
/// Nothing it was owed could be put for as long as the endpoint allows.
pub const ZEXT_TRANSFER_END_STALLED: zext_transfer_endpoint_end_t = 8;

/// What a receiver answered an offer, or the end of a transfer, by the protocol's word for it.
pub type zext_transfer_answer_t = u8;
/// It answered none, or none the protocol names.
pub const ZEXT_TRANSFER_ANSWER_NONE: zext_transfer_answer_t = 0;
pub const ZEXT_TRANSFER_ANSWER_ACCEPTED: zext_transfer_answer_t = 1;
pub const ZEXT_TRANSFER_ANSWER_NO_ROOM: zext_transfer_answer_t = 2;
pub const ZEXT_TRANSFER_ANSWER_BUSY: zext_transfer_answer_t = 3;
pub const ZEXT_TRANSFER_ANSWER_UNSUPPORTED: zext_transfer_answer_t = 4;
pub const ZEXT_TRANSFER_ANSWER_INVALID_SIZE: zext_transfer_answer_t = 5;
pub const ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER: zext_transfer_answer_t = 6;
/// `not_held`: asked the end of a transfer, it does not hold the message whole. An answer to an
/// end, never to an offer.
pub const ZEXT_TRANSFER_ANSWER_NOT_HELD: zext_transfer_answer_t = 7;

/// What ended a message being received before it was whole.
pub type zext_transfer_failure_t = u8;
pub const ZEXT_TRANSFER_FAILURE_BROKEN: zext_transfer_failure_t = 0;
pub const ZEXT_TRANSFER_FAILURE_INCOMPLETE: zext_transfer_failure_t = 1;
pub const ZEXT_TRANSFER_FAILURE_ABORTED: zext_transfer_failure_t = 2;
pub const ZEXT_TRANSFER_FAILURE_LEASE: zext_transfer_failure_t = 3;
pub const ZEXT_TRANSFER_FAILURE_CANCELLED: zext_transfer_failure_t = 4;
pub const ZEXT_TRANSFER_FAILURE_VERSION: zext_transfer_failure_t = 5;
pub const ZEXT_TRANSFER_FAILURE_GONE: zext_transfer_failure_t = 6;
/// The program rejected it whole (`zext_transfer_endpoint_judge`).
pub const ZEXT_TRANSFER_FAILURE_REJECTED: zext_transfer_failure_t = 7;

/// Why an endpoint gives a transfer up, as the abort it sends says, by the protocol's word for it.
pub type zext_transfer_abort_reason_t = u8;
/// None: the message is kept.
pub const ZEXT_TRANSFER_ABORT_REASON_NONE: zext_transfer_abort_reason_t = 0;
/// "broken": the message cannot become whole, or the program will not take it.
pub const ZEXT_TRANSFER_ABORT_REASON_BROKEN: zext_transfer_abort_reason_t = 1;
/// "lease": silent, or not judged, for longer than it may.
pub const ZEXT_TRANSFER_ABORT_REASON_LEASE: zext_transfer_abort_reason_t = 2;
/// "gone": no link reaches the other side any more.
pub const ZEXT_TRANSFER_ABORT_REASON_GONE: zext_transfer_abort_reason_t = 3;
/// A value of the protocol's own, which the program states beside the reason, whether the
/// protocol's description names it or not.
pub const ZEXT_TRANSFER_ABORT_REASON_STATED: zext_transfer_abort_reason_t = 4;

/// Which numbers of an event a message said (`zext_transfer_endpoint_event_t`'s has).
pub type zext_transfer_has_t = u16;
pub const ZEXT_TRANSFER_HAS_SENDER: zext_transfer_has_t = 1;
pub const ZEXT_TRANSFER_HAS_TARGET: zext_transfer_has_t = 2;
pub const ZEXT_TRANSFER_HAS_TOTAL: zext_transfer_has_t = 4;
pub const ZEXT_TRANSFER_HAS_REASON: zext_transfer_has_t = 8;
pub const ZEXT_TRANSFER_HAS_RESULT: zext_transfer_has_t = 16;
pub const ZEXT_TRANSFER_HAS_KEY: zext_transfer_has_t = 32;

/// How much an endpoint holds at once, sized by the program (`read_in`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_endpoint_shape_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The messages being sent at once.
    pub messages: usize,
    /// The receivers of all of them together.
    pub receivers: usize,
    /// The messages being received at once.
    pub places: usize,
    /// The bytes of the longest message received.
    pub place_bytes: usize,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_endpoint_shape_t, messages) == W);
    assert!(offset_of!(zext_transfer_endpoint_shape_t, receivers) == 2 * W);
    assert!(offset_of!(zext_transfer_endpoint_shape_t, places) == 3 * W);
    assert!(offset_of!(zext_transfer_endpoint_shape_t, place_bytes) == 4 * W);
    assert!(size_of::<zext_transfer_endpoint_shape_t>() == 5 * W);
};

impl Default for zext_transfer_endpoint_shape_t {
    /// An endpoint of nothing: it neither sends nor receives.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            messages: 0,
            receivers: 0,
            places: 0,
            place_bytes: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct.
crate::sized_in::sized_in!(unsafe zext_transfer_endpoint_shape_t);

/// How an endpoint conducts its transfers, sized by the program (`read_in`): 96
/// bytes on every target, with no padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_endpoint_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The number this node is known by, as the sender and the receiver of a transfer.
    pub me: u64,
    /// The id its transfers have, their counting bits apart.
    pub id: u64,
    /// The count of its first transfer's id.
    pub first: u64,
    /// The most bytes of a message one piece carries, sending and receiving; 0 the most a piece can
    /// carry.
    pub piece_bytes: u32,
    /// How long a receiver's answer to an offer is awaited.
    pub answer_ms: u32,
    /// How often an offer is made in all before its receiver is given up.
    pub offers: u32,
    /// How often a busy receiver is asked again in one transfer.
    pub busy_retries: u32,
    /// The least time before a busy receiver is asked again, whatever it says.
    pub retry_min_ms: u32,
    /// The most time before a busy receiver is asked again, whatever it says.
    pub retry_max_ms: u32,
    /// How long a receiver's word on the end of a transfer is awaited.
    pub end_ms: u32,
    /// How often a receiver is asked for it in all.
    pub ends: u32,
    /// How long a transfer received may be silent where its sender states no time; 0 for ever.
    pub lease_ms: u32,
    /// How long a place still names the transfer of a message given back.
    pub linger_ms: u32,
    /// The most bytes one sample the endpoint puts may have; 0 the default, 1400.
    pub put_bytes: u32,
    /// How long a receiver may go with none of its puts taken before it is given up; 0 the
    /// default, 500.
    pub stall_ms: u32,
    /// How long the program has to judge a transfer offered before its sender is told the
    /// receiver is busy; 0 the default, 500.
    pub decide_ms: u32,
    /// How long the program has to judge a message before it is given up and its sender told the
    /// reason `lease`; 0 the default, 500.
    pub judge_ms: u32,
    /// A C `bool`, read as the byte the program wrote, any value but 0 true: the program judges
    /// each transfer offered that there is room for, told `ZEXT_TRANSFER_EVENT_OFFERED` and
    /// answering with `zext_transfer_endpoint_admit`. False: every one is taken.
    pub decides: u8,
    /// As [`Self::decides`]: the program judges each message received whole, told
    /// `ZEXT_TRANSFER_EVENT_RECEIVED` that asks and answering with `zext_transfer_endpoint_judge`.
    /// False: every one is kept.
    pub judges: u8,
    /// As [`Self::decides`]: `first` goes on from the ids an endpoint this node had before sent
    /// under, and it sends at once. False: it puts nothing of what it sends, and takes nothing it hears
    /// for an answer to it, for three times `lease_ms` since it is first told the time.
    pub continues: u8,
    /// Zero.
    pub reserved: [u8; 5],
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_endpoint_options_t, me) == 8);
    assert!(offset_of!(zext_transfer_endpoint_options_t, first) == 24);
    assert!(offset_of!(zext_transfer_endpoint_options_t, piece_bytes) == 32);
    assert!(offset_of!(zext_transfer_endpoint_options_t, linger_ms) == 68);
    assert!(offset_of!(zext_transfer_endpoint_options_t, put_bytes) == 72);
    assert!(offset_of!(zext_transfer_endpoint_options_t, decide_ms) == 80);
    assert!(offset_of!(zext_transfer_endpoint_options_t, judge_ms) == 84);
    assert!(offset_of!(zext_transfer_endpoint_options_t, decides) == 88);
    assert!(offset_of!(zext_transfer_endpoint_options_t, continues) == 90);
    assert!(size_of::<zext_transfer_endpoint_options_t>() == 96);
};

impl Default for zext_transfer_endpoint_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            me: 0,
            id: 0,
            first: 1,
            piece_bytes: 0,
            answer_ms: 1000,
            offers: 3,
            busy_retries: 3,
            retry_min_ms: 100,
            retry_max_ms: 1000,
            end_ms: 1000,
            ends: 3,
            lease_ms: 5000,
            linger_ms: 5000,
            put_bytes: PUT_BYTES,
            stall_ms: STALL_MS,
            decide_ms: DECIDE_MS,
            judge_ms: JUDGE_MS,
            decides: 0,
            judges: 0,
            continues: 0,
            reserved: [0; 5],
        }
    }
}

/// The most bytes of a sample an endpoint puts, where its options state none.
const PUT_BYTES: u32 = 1400;

/// How long a receiver may go with none of its puts taken, where its options state none.
const STALL_MS: u32 = 500;

/// How long the program has to judge a transfer offered, where its options state none.
const DECIDE_MS: u32 = 500;

/// How long the program has to judge a message received whole, where its options state none.
const JUDGE_MS: u32 = 500;

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct.
crate::sized_in::sized_in!(unsafe zext_transfer_endpoint_options_t, reserved: [
    reserved_size,
    reserved,
]);

/// What a message is sent with beside its receivers, sized by the program (`read_in`): 24 bytes on
/// every target, with no padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_send_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The instance of the message sent, for a protocol whose messages state a key.
    pub key: u64,
    /// A C `bool`, read as the byte the program wrote, any value but 0 true: `key` is read. False:
    /// no key is named.
    pub has_key: u8,
    /// Zero.
    pub reserved: [u8; 7],
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_send_options_t, key) == 8);
    assert!(offset_of!(zext_transfer_send_options_t, has_key) == 16);
    assert!(size_of::<zext_transfer_send_options_t>() == 24);
};

impl Default for zext_transfer_send_options_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            key: 0,
            has_key: 0,
            reserved: [0; 7],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct.
crate::sized_in::sized_in!(unsafe zext_transfer_send_options_t, reserved: [
    reserved_size,
    reserved,
]);

/// The defaults the send options' default door of each ABI writes: no key.
pub(super) const SEND_DEFAULTS: Defaults = defaults!(sized zext_transfer_send_options_t);

/// One receiver of a message sent: 24 bytes on every target. An element of an array, so it has no
/// `struct_size` and never grows.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_transfer_recipient_t {
    /// The number the protocol knows it by.
    pub number: u64,
    /// The node its samples are put to, on a channel whose samples are put to one.
    pub node: z_id_t,
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_recipient_t, node) == 8);
    assert!(size_of::<zext_transfer_recipient_t>() == 24);
};

/// A sample to put, written into a struct the program sized (`Out`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_transfer_put_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Its payload, in the endpoint's own area: valid until the next put is asked for, or the
    /// drop.
    pub bytes: *const u8,
    /// The length of `bytes`.
    pub len: usize,
    /// The channel whose key it is put on, by its place in the protocol's list.
    pub channel: usize,
    /// The node it is put to, when `has_node`.
    pub node: z_id_t,
    /// A `ZEXT_TRANSFER_CLASS_*`.
    pub kind: zext_transfer_class_t,
    /// A `ZEXT_TRANSFER_TO_*`.
    pub to: zext_transfer_to_t,
    /// Whether it is for one node, `node`.
    pub has_node: bool,
    pub reserved: [u8; core::mem::size_of::<usize>() - 3],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_put_t, bytes) == W);
    assert!(offset_of!(zext_transfer_put_t, len) == 2 * W);
    assert!(offset_of!(zext_transfer_put_t, channel) == 3 * W);
    assert!(offset_of!(zext_transfer_put_t, node) == 4 * W);
    assert!(offset_of!(zext_transfer_put_t, kind) == 4 * W + 16);
    assert!(offset_of!(zext_transfer_put_t, has_node) == 4 * W + 18);
    assert!(offset_of!(zext_transfer_put_t, reserved) == 4 * W + 19);
    assert!(size_of::<zext_transfer_put_t>() == 5 * W + 16);
};

impl Default for zext_transfer_put_t {
    /// No sample, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            bytes: core::ptr::null(),
            len: 0,
            channel: 0,
            node: z_id_t { id: [0; 16] },
            kind: ZEXT_TRANSFER_CLASS_OFFER,
            to: ZEXT_TRANSFER_TO_KEY,
            has_node: false,
            reserved: [0; core::mem::size_of::<usize>() - 3],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_transfer_put_t);

/// What came of a message, written into a struct the program sized (`Out`): 112 bytes
/// on a 64-bit target, 104 on a 32-bit one, with no padding. A number that does not apply is 0.
/// `key` lies past the base: a program whose struct ends before it is not written it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_transfer_endpoint_event_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The message received whole, in the program's storage until it is given back; null for
    /// another event.
    pub whole: *const u8,
    /// The length of `whole`.
    pub whole_len: usize,
    /// The id of the transfer received; 0 for a protocol that states none.
    pub id: u64,
    /// The number of the message it moved, when a message said it.
    pub target: u64,
    /// The key of the instance of the message received, when a message said it.
    pub key: u64,
    /// The number its sender is known by, when a message said it.
    pub sender: u64,
    /// The number of the receiver a message sent is over for.
    pub receiver: u64,
    /// The bytes it moved, when a message said it.
    pub total: u64,
    /// How many bytes of a message that failed had arrived.
    pub bytes: u64,
    /// The reason its sender gave a transfer up for, when it said one.
    pub reason: u64,
    /// What that receiver last said of it, when it said something.
    pub result: u64,
    /// The message sent, by the number its send gave it.
    pub message: u32,
    /// The place a message received whole lies in, until it is given back.
    pub place: u32,
    /// The `ZEXT_TRANSFER_HAS_*` bits of the numbers a message said.
    pub has: zext_transfer_has_t,
    /// A `ZEXT_TRANSFER_EVENT_*`.
    pub kind: zext_transfer_endpoint_event_kind_t,
    /// For `ZEXT_TRANSFER_EVENT_RECEIVER_ENDED`, a `ZEXT_TRANSFER_END_*`.
    pub end: zext_transfer_endpoint_end_t,
    /// For `ZEXT_TRANSFER_EVENT_FAILED`, a `ZEXT_TRANSFER_FAILURE_*`.
    pub failure: zext_transfer_failure_t,
    /// For `ZEXT_TRANSFER_EVENT_RECEIVER_ENDED`, the `ZEXT_TRANSFER_ANSWER_*` of the receiver's
    /// answer to the offer.
    pub answer: zext_transfer_answer_t,
    /// For `ZEXT_TRANSFER_EVENT_OFFERED`, true when the program is to take or refuse the transfer
    /// with `zext_transfer_endpoint_admit`; false for one of a protocol with no offer, which opened
    /// with its first piece, is received, and is given up with
    /// `zext_transfer_endpoint_cancel_received`. For `ZEXT_TRANSFER_EVENT_RECEIVED`, true when the
    /// program is to keep or reject the message with `zext_transfer_endpoint_judge`, which it does
    /// not give back until then.
    pub asks: bool,
    /// Zero.
    pub reserved: u8,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const WORD: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_endpoint_event_t, whole) == 8);
    assert!(offset_of!(zext_transfer_endpoint_event_t, whole_len) == 8 + WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, id) == 8 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, target) == 16 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, key) == 24 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, sender) == 32 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, receiver) == 40 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, total) == 48 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, bytes) == 56 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, reason) == 64 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, result) == 72 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, message) == 80 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, place) == 84 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, has) == 88 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, kind) == 90 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, end) == 91 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, failure) == 92 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, answer) == 93 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, asks) == 94 + 2 * WORD);
    assert!(offset_of!(zext_transfer_endpoint_event_t, reserved) == 95 + 2 * WORD);
    assert!(size_of::<zext_transfer_endpoint_event_t>() == 96 + 2 * WORD);
};

impl Default for zext_transfer_endpoint_event_t {
    /// No event, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            id: 0,
            sender: 0,
            target: 0,
            total: 0,
            reason: 0,
            bytes: 0,
            receiver: 0,
            result: 0,
            message: 0,
            place: 0,
            kind: ZEXT_TRANSFER_EVENT_NONE,
            end: 0,
            failure: 0,
            answer: ZEXT_TRANSFER_ANSWER_NONE,
            has: 0,
            asks: false,
            reserved: 0,
            whole: core::ptr::null(),
            whole_len: 0,
            key: 0,
        }
    }
}

/// What an endpoint counted since it was made, written by `zext_transfer_endpoint_get_counts`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_transfer_endpoint_counts_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: what `struct_size` leaves of its eight bytes.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The answers, words on an end and aborts not taken, as another node had answered first under
    /// the number of a receiver whose node the program did not say.
    pub other_answers: u64,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_endpoint_counts_t, other_answers) == 8);
    assert!(size_of::<zext_transfer_endpoint_counts_t>() == 16);
};

impl Default for zext_transfer_endpoint_counts_t {
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            other_answers: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_transfer_endpoint_counts_t);

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_transfer_endpoint_event_t);

impl zext_transfer_endpoint_event_t {
    /// Say the numbers of `offer`, with the bits of those a message said.
    fn say(&mut self, offer: &Offer) {
        self.id = offer.id;
        for (value, bit, field) in [
            (offer.sender, ZEXT_TRANSFER_HAS_SENDER, &mut self.sender),
            (offer.target, ZEXT_TRANSFER_HAS_TARGET, &mut self.target),
            (offer.total, ZEXT_TRANSFER_HAS_TOTAL, &mut self.total),
            (offer.key, ZEXT_TRANSFER_HAS_KEY, &mut self.key),
        ] {
            if let Some(value) = value {
                *field = value;
                self.has |= bit;
            }
        }
    }

    /// Say that `offer` holds `place`, and whether the program is asked of it.
    fn say_held(
        &mut self,
        kind: zext_transfer_endpoint_event_kind_t,
        place: usize,
        offer: &Offer,
        asks: bool,
    ) {
        self.kind = kind;
        self.place = u32::try_from(place).unwrap_or(u32::MAX);
        self.asks = asks;
        self.say(offer);
    }
}

/// The C value of a class.
fn class_of(class: Class) -> zext_transfer_class_t {
    match class {
        Class::Offer => ZEXT_TRANSFER_CLASS_OFFER,
        Class::Answer => ZEXT_TRANSFER_CLASS_ANSWER,
        Class::Piece => ZEXT_TRANSFER_CLASS_PIECE,
        Class::End => ZEXT_TRANSFER_CLASS_END,
        Class::EndAnswer => ZEXT_TRANSFER_CLASS_END_ANSWER,
        Class::Abort => ZEXT_TRANSFER_CLASS_ABORT,
        Class::AbortAnswer => ZEXT_TRANSFER_CLASS_ABORT_ANSWER,
    }
}

/// The C value of a receiver's end.
fn end_of(end: End) -> zext_transfer_endpoint_end_t {
    match end {
        End::Released => ZEXT_TRANSFER_END_RELEASED,
        End::Sent => ZEXT_TRANSFER_END_SENT,
        End::Unconfirmed => ZEXT_TRANSFER_END_UNCONFIRMED,
        End::Refused => ZEXT_TRANSFER_END_REFUSED,
        End::Unanswered => ZEXT_TRANSFER_END_UNANSWERED,
        End::Aborted => ZEXT_TRANSFER_END_ABORTED,
        End::Gone => ZEXT_TRANSFER_END_GONE,
        End::Cancelled => ZEXT_TRANSFER_END_CANCELLED,
        End::Stalled => ZEXT_TRANSFER_END_STALLED,
    }
}

/// The C value of a receiver's answer to an offer.
fn answer_of(result: OfferResult) -> zext_transfer_answer_t {
    match result {
        OfferResult::Accepted => ZEXT_TRANSFER_ANSWER_ACCEPTED,
        OfferResult::NoRoom => ZEXT_TRANSFER_ANSWER_NO_ROOM,
        OfferResult::Busy => ZEXT_TRANSFER_ANSWER_BUSY,
        OfferResult::Unsupported => ZEXT_TRANSFER_ANSWER_UNSUPPORTED,
        OfferResult::InvalidSize => ZEXT_TRANSFER_ANSWER_INVALID_SIZE,
        OfferResult::InvalidParameter => ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER,
        OfferResult::NotHeld => ZEXT_TRANSFER_ANSWER_NOT_HELD,
    }
}

/// The C value of a failure.
fn failure_of(why: Failure) -> zext_transfer_failure_t {
    match why {
        Failure::Broken => ZEXT_TRANSFER_FAILURE_BROKEN,
        Failure::Incomplete => ZEXT_TRANSFER_FAILURE_INCOMPLETE,
        Failure::Aborted => ZEXT_TRANSFER_FAILURE_ABORTED,
        Failure::Lease => ZEXT_TRANSFER_FAILURE_LEASE,
        Failure::Cancelled => ZEXT_TRANSFER_FAILURE_CANCELLED,
        Failure::Version => ZEXT_TRANSFER_FAILURE_VERSION,
        Failure::Gone => ZEXT_TRANSFER_FAILURE_GONE,
        Failure::Rejected => ZEXT_TRANSFER_FAILURE_REJECTED,
    }
}

/// The node a zenoh id names, as the endpoint hands it back.
pub(super) fn node_of(zid: &z_id_t) -> Node {
    Node::from_le_bytes(zid.id)
}

/// The zenoh id of a node the endpoint hands back.
pub(super) fn zid_of(node: Node) -> z_id_t {
    z_id_t {
        id: node.to_le_bytes(),
    }
}

/// The sample `put` as C reads it.
fn put_of(put: &Put<'_>) -> zext_transfer_put_t {
    zext_transfer_put_t {
        bytes: put.bytes.as_ptr(),
        len: put.bytes.len(),
        channel: put.channel,
        node: put.node.map_or(z_id_t { id: [0; 16] }, zid_of),
        kind: class_of(put.class),
        to: match put.to {
            To::Key => ZEXT_TRANSFER_TO_KEY,
            To::Node => ZEXT_TRANSFER_TO_NODE,
        },
        has_node: put.node.is_some(),
        ..zext_transfer_put_t::default()
    }
}

/// The sentence a message refused is told by.
fn refused_send(why: SendRefused) -> &'static CStr {
    match why {
        SendRefused::Empty => c"the message has no bytes",
        SendRefused::TooLarge => c"the message has more bytes than the protocol moves",
        SendRefused::NoReceiver => c"the message goes to no receiver",
        SendRefused::SameReceiver => c"one receiver is named twice",
        SendRefused::NoRoom => c"the endpoint holds no more messages or receivers at once",
        SendRefused::Unwritable => c"a number of the message does not fit its place in the protocol",
        SendRefused::Key => {
            c"a key is named and the protocol has no place for one, or the other way"
        }
        SendRefused::Node => {
            c"a receiver's node is not given, and the protocol has no answer to an offer on a key to learn it from"
        }
    }
}

/// What the endpoint borrows for as long as it lives: made once, when the endpoint is, and let go
/// once, after it.
pub(super) struct Held(*mut Parts<'static>);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: made by `Box::into_raw` in `read_parts` and let go once, here; the endpoint that
        // borrowed it is a field `State` declares before this one, dropped first.
        unsafe { Box::from_raw(self.0) }.release();
    }
}

impl Held {
    /// The protocol, for as long as the endpoint lives.
    pub(super) fn protocol(&self) -> &TransferProtocol {
        // SAFETY: made in `read_parts` and let go only by the drop; nothing writes it.
        unsafe { &(*self.0).protocol }
    }
}

/// What binds an endpoint to a session, which then carries its samples and keeps its time: the
/// door module's `Bound`, a binding of its own where its ABI has one and `()` where it has none.
pub(super) trait Binding: Sized {
    /// The endpoint bound to no session, as it is made.
    const UNBOUND: Self;
    /// Whether the endpoint is bound, whose samples, puts and time are then the session's.
    fn is_bound(&self) -> bool;
    /// The time a door handed `given` acts at: the binding's clock's when it is bound.
    fn now_ms(&self, given: u64) -> u64;
}

impl Binding for () {
    const UNBOUND: Self = ();

    fn is_bound(&self) -> bool {
        false
    }

    fn now_ms(&self, given: u64) -> u64 {
        given
    }
}

/// What a handle word holds, behind its lock.
pub(super) struct State {
    /// The session the endpoint is bound to; undone before the endpoint is let go.
    pub(super) bound: Bound,
    /// Declared before what it borrows, so it is dropped first.
    pub(super) endpoint: Endpoint<'static, 'static>,
    /// The area a sample is written into, as long as the longest the endpoint puts.
    pub(super) sample: Vec<u8>,
    /// The receivers of the message being sent, as the endpoint reads them: room for every
    /// receiver the shape holds, so a send allocates nothing.
    pub(super) to: Vec<Receiver>,
    /// The receivers the shape holds.
    pub(super) receivers: usize,
    pub(super) held: Held,
}

/// Whether the endpoint is bound to a session, whose samples, puts and time are then its own.
fn bound(state: &State) -> bool {
    Binding::is_bound(&state.bound)
}

/// The time a door handed `now_ms` acts at: the binding's clock's for an endpoint bound to a
/// session, which keeps its own time.
fn now_of(state: &State, now_ms: u64) -> u64 {
    Binding::now_ms(&state.bound, now_ms)
}

/// The state behind the handle word at `word`, locked; `None` for null and the gravestone. One
/// body, which every door that only acts on the state begins with.
///
/// # Safety
/// `word` is null or the handle word of an endpoint, which outlives the guard.
#[inline(never)]
unsafe fn state_of<'a>(word: *const *mut c_void) -> Option<ThreadsMutexGuard<'a, State>> {
    Some(locked(behind::<State>(word)?))
}

/// The code of a door that names a thing: whether it was there.
fn found(is_there: bool) -> ZResult {
    if is_there {
        OK
    } else {
        NOT_FOUND
    }
}

/// The bytes of storage `shape` takes: its places' room. `None` past what one object may
/// span, or for more places or messages than an event can name.
fn storage_of(shape: &zext_transfer_endpoint_shape_t) -> Option<usize> {
    let named = u32::MAX as usize;
    if shape.places > named || shape.messages > named {
        return None;
    }
    shape
        .places
        .checked_mul(shape.place_bytes)
        .filter(|bytes| *bytes <= isize::MAX as usize)
}

/// The body of the storage size door: the bytes of storage an endpoint of `shape` takes,
/// written to `out`.
///
/// # Safety
/// `shape` is null or a struct of `struct_size` readable bytes; `out` is null or writable.
pub(super) unsafe fn storage_size(
    shape: *const zext_transfer_endpoint_shape_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return NULL;
        }
        let shape = match read_in(shape) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        match storage_of(&shape) {
            Some(bytes) => {
                *out = bytes;
                OK
            }
            None => INVALID,
        }
    })
}

/// The body of the door that makes an endpoint: the handle of an endpoint of the protocol
/// `protocol_json` describes, written to `*this_`, which holds null on every error.
///
/// # Safety
/// `this_` is null or a writable handle word; `storage` is null or writable for `len` bytes, left
/// to the endpoint until it is dropped; `shape` and `options` are null or structs of their
/// `struct_size`; `protocol_json` is null or a NUL-terminated C string; `refusal` is null or
/// writable.
pub(super) unsafe fn new_in(
    this_: *mut *mut c_void,
    storage: *mut u8,
    len: usize,
    shape: *const zext_transfer_endpoint_shape_t,
    protocol_json: *const c_char,
    options: *const zext_transfer_endpoint_options_t,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        if this_.is_null() {
            return NULL;
        }
        *this_ = core::ptr::null_mut();
        if protocol_json.is_null() {
            return NULL;
        }
        let shape: zext_transfer_endpoint_shape_t = match read_in(shape) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        let options = match endpoint_options(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        let Some(need) = storage_of(&shape) else {
            return INVALID;
        };
        if need != 0 && storage.is_null() {
            return NULL;
        }
        if len < need {
            return short_storage(need, len);
        }
        let Some(text) = utf8_arg(protocol_json) else {
            return INVALID;
        };
        let held = match read_parts(text, &shape, refusal) {
            Ok(held) => held,
            Err(code) => return code,
        };
        let room = if need == 0 {
            &mut []
        } else {
            core::slice::from_raw_parts_mut(storage, need)
        };
        match made(held, room, options, shape.receivers) {
            Ok(Some(handle)) => {
                *this_ = handle;
                OK
            }
            Ok(None) => NO_MEMORY,
            Err(why) => {
                refuse_endpoint(refusal, why);
                REFUSED
            }
        }
    })
}

/// The defaults the options default door of each ABI writes: those of the endpoint.
pub(super) const ENDPOINT_DEFAULTS: Defaults = defaults!(sized zext_transfer_endpoint_options_t, &[
    preset!(zext_transfer_endpoint_options_t, first: u64 = 1),
    preset!(zext_transfer_endpoint_options_t, answer_ms: u32 = 1000),
    preset!(zext_transfer_endpoint_options_t, offers: u32 = 3),
    preset!(zext_transfer_endpoint_options_t, busy_retries: u32 = 3),
    preset!(zext_transfer_endpoint_options_t, retry_min_ms: u32 = 100),
    preset!(zext_transfer_endpoint_options_t, retry_max_ms: u32 = 1000),
    preset!(zext_transfer_endpoint_options_t, end_ms: u32 = 1000),
    preset!(zext_transfer_endpoint_options_t, ends: u32 = 3),
    preset!(zext_transfer_endpoint_options_t, lease_ms: u32 = 5000),
    preset!(zext_transfer_endpoint_options_t, linger_ms: u32 = 5000),
    preset!(zext_transfer_endpoint_options_t, put_bytes: u32 = PUT_BYTES),
    preset!(zext_transfer_endpoint_options_t, stall_ms: u32 = STALL_MS),
    preset!(zext_transfer_endpoint_options_t, decide_ms: u32 = DECIDE_MS),
    preset!(zext_transfer_endpoint_options_t, judge_ms: u32 = JUDGE_MS),
]);

/// The options `options` states (null: the defaults) as the endpoint takes them;
/// `UNSUPPORTED` for a reserved byte set, so a later field can take those bytes without
/// a program's stray byte meaning it.
///
/// # Safety
/// `options` is null or a struct of its `struct_size`.
pub(super) unsafe fn endpoint_options(
    options: *const zext_transfer_endpoint_options_t,
) -> Result<Options, ZResult> {
    let options = if options.is_null() {
        zext_transfer_endpoint_options_t::default()
    } else {
        read_in(options)?
    };
    let reserved = options.reserved_size.iter().chain(&options.reserved);
    if reserved.copied().any(|byte| byte != 0) {
        return Err(UNSUPPORTED);
    }
    let or = |value: u32, default: u32| match value {
        0 => default,
        value => value,
    };
    Ok(Options {
        me: options.me,
        id: options.id,
        first: options.first,
        continues: options.continues != 0,
        piece_bytes: usize::try_from(options.piece_bytes).unwrap_or(usize::MAX),
        answer_ms: u64::from(options.answer_ms),
        offers: options.offers,
        busy_retries: options.busy_retries,
        retry_min_ms: u64::from(options.retry_min_ms),
        retry_max_ms: u64::from(options.retry_max_ms),
        end_ms: u64::from(options.end_ms),
        ends: options.ends,
        lease_ms: u64::from(options.lease_ms),
        linger_ms: u64::from(options.linger_ms),
        put_bytes: usize::try_from(or(options.put_bytes, PUT_BYTES)).unwrap_or(usize::MAX),
        stall_ms: u64::from(or(options.stall_ms, STALL_MS)),
        decides: options.decides != 0,
        decide_ms: u64::from(or(options.decide_ms, DECIDE_MS)),
        judges: options.judges != 0,
        judge_ms: u64::from(or(options.judge_ms, JUDGE_MS)),
    })
}

/// What an endpoint of the protocol `text` describes borrows, with the slots of `shape`, or the code
/// of why there is none, the reason in `refusal` where it is the protocol's. Out of line, so the parse's answer, its refusal among them, is in a
/// frame of its own and not beside the endpoint made after it.
///
/// # Safety
/// `refusal` is null or writable.
#[inline(never)]
unsafe fn read_parts(
    text: &str,
    shape: &zext_transfer_endpoint_shape_t,
    refusal: *mut z_owned_string_t,
) -> Result<Held, ZResult> {
    match Parts::read(text, shape.messages, shape.receivers, shape.places) {
        Ok(parts) => Ok(Held(Box::into_raw(parts))),
        Err(why) => Err(refuse_protocol(refusal, &why)),
    }
}

/// Tell `refusal` why the protocol is refused, in a frame only a refusal takes: the code of the
/// refusal, or of a heap with no room for what is read or for the reason.
///
/// # Safety
/// `refusal` is null or writable.
#[cold]
#[inline(never)]
unsafe fn refuse_protocol(refusal: *mut z_owned_string_t, why: &DocError) -> ZResult {
    if why.is_no_room() {
        return NO_MEMORY;
    }
    match try_sentence!["transfer protocol: ", why] {
        Ok(text) => {
            write_refusal(refusal, &text);
            REFUSED
        }
        Err(_) => NO_MEMORY,
    }
}

/// The endpoint of the protocol `held` keeps, receiving in `room` as `options` says, boxed with
/// the rest of its state behind a handle word, or why none is made, `None` where the heap has no
/// room for them. The boxes are taken once the protocol is judged fit, the state's last, and the endpoint and each other part written in it where it stays
/// (`adopt_in`), so none of them is a value whole in a frame on its way there.
// `held`'s protocol and slots are the endpoint's until `Held` frees them, after the endpoint is
// dropped; `room` is the program's, lent until the drop.
#[inline(never)]
fn made(
    held: Held,
    room: &'static mut [u8],
    options: Options,
    receivers: usize,
) -> Result<Option<*mut c_void>, NewRefused> {
    // SAFETY: the parts were made in `read_parts` and are let go by the drop of `held` alone, after
    // the endpoint that borrows them.
    let (plan, storage) = unsafe { (*held.0).lend(room) };
    let admitted = Endpoint::fit(plan, options, storage)?;
    let (Some(sample), Ok(to)) = (zeroed_bytes(admitted.sample_bytes()), heap_rows(receivers))
    else {
        return Ok(None);
    };
    // SAFETY: each field of the state is written once, at the place `adopt_in` hands, before it
    // returns.
    let handle = unsafe {
        adopt_in(|state: *mut State| {
            Endpoint::new_in(
                &mut *addr_of_mut!((*state).endpoint)
                    .cast::<MaybeUninit<Endpoint<'static, 'static>>>(),
                admitted,
            );
            addr_of_mut!((*state).sample).write(sample);
            addr_of_mut!((*state).to).write(to);
            addr_of_mut!((*state).receivers).write(receivers);
            addr_of_mut!((*state).held).write(held);
            addr_of_mut!((*state).bound).write(<Bound as Binding>::UNBOUND);
        })
    };
    Ok(handle)
}

/// Tell `refusal` why no endpoint is made of the options and the protocol, in a frame only a
/// refusal takes.
///
/// # Safety
/// `refusal` is null or writable.
#[cold]
#[inline(never)]
unsafe fn refuse_endpoint(refusal: *mut z_owned_string_t, why: NewRefused) {
    let text = match why {
        NewRefused::NoPiece => c"transfer protocol: no class of its messages is a piece",
        NewRefused::NoPieceBytes => {
            c"options: piece_bytes is 0, and nothing bounds the size of a piece"
        }
        NewRefused::PieceBytes => {
            c"options: piece_bytes is more than a piece carries in a sample of put_bytes, or \
             other than the size the transfer protocol states"
        }
        NewRefused::PutBytes => {
            c"options: put_bytes is less than a message of the transfer protocol, or a \
             piece's header"
        }
        // A `stall_ms`, `decide_ms` or `judge_ms` of 0 is read as the default.
        NewRefused::StallMs => c"options: stall_ms is 0",
        NewRefused::DecideMs => c"options: decide_ms is 0",
        NewRefused::JudgeMs => c"options: judge_ms is 0",
        NewRefused::EndsPastLease => c"options: end_ms times ends is more than lease_ms",
        NewRefused::JudgingPastLease => {
            c"options: decide_ms or judge_ms, where the program judges, is more than lease_ms"
        }
    };
    tell_refusal(refusal, text);
}

/// The body of the door that finds a channel by its name in the protocol's list.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn find_channel(
    this_: *const *mut c_void,
    name: *const c_char,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(state) = state_of(this_) else {
            return NULL;
        };
        if name.is_null() || out.is_null() {
            return NULL;
        }
        let Some(name) = utf8_arg(name) else {
            return INVALID;
        };
        match state.held.protocol().channel(name) {
            Some(at) => {
                *out = at;
                OK
            }
            None => NOT_FOUND,
        }
    })
}

/// The body of the door that hands the endpoint a sample received on a channel's key.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn receive(
    this_: *const *mut c_void,
    channel: usize,
    payload: *const u8,
    len: usize,
    from: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        if payload.is_null() && len != 0 {
            return NULL;
        }
        let from = (!from.is_null()).then(|| node_of(&*from));
        if bound(&state) || channel >= state.held.protocol().channels().len() {
            return INVALID;
        }
        let payload = bytes_arg(payload, len);
        match state.endpoint.receive(channel, payload, from, now_ms) {
            Ok(()) => OK,
            Err(_) => WIRE,
        }
    })
}

/// The key `options` names (null: none); `UNSUPPORTED` for a reserved byte set.
///
/// # Safety
/// `options` is null or a struct of its `struct_size`.
unsafe fn key_of(options: *const zext_transfer_send_options_t) -> Result<Option<u64>, ZResult> {
    if options.is_null() {
        return Ok(None);
    }
    let options = read_in(options)?;
    let reserved = options.reserved_size.iter().chain(&options.reserved);
    if reserved.copied().any(|byte| byte != 0) {
        return Err(UNSUPPORTED);
    }
    Ok((options.has_key != 0).then_some(options.key))
}

/// The body of the door that sends a message: `message` and `to` are a pointer and a count.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn send_message(
    this_: *const *mut c_void,
    (message, len): (*const u8, usize),
    target: u64,
    (recipients, count): (*const zext_transfer_recipient_t, usize),
    options: *const zext_transfer_send_options_t,
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        if (message.is_null() && len != 0) || (recipients.is_null() && count != 0) {
            return NULL;
        }
        let key = match key_of(options) {
            Ok(key) => key,
            Err(code) => return code,
        };
        let State {
            endpoint,
            to,
            receivers,
            ..
        } = &mut *state;
        if count > *receivers {
            tell_refusal(refusal, refused_send(SendRefused::NoRoom));
            return FULL;
        }
        let named = if count == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(recipients, count)
        };
        to.clear();
        to.extend(named.iter().map(|one| Receiver {
            number: one.number,
            // No zenoh id is zero.
            node: Some(node_of(&one.node)).filter(|node| *node != 0),
        }));
        // The caller's: the bytes stay as they are until the message is over, which the endpoint
        // reads them until.
        let whole: &'static [u8] = bytes_arg(message, len);
        match endpoint.send(whole, target, key, to.as_slice()) {
            Ok(number) => {
                if !out_message.is_null() {
                    *out_message = number;
                }
                OK
            }
            Err(why) => {
                tell_refusal(refusal, refused_send(why));
                match why {
                    SendRefused::NoRoom => FULL,
                    _ => INVALID,
                }
            }
        }
    })
}

/// The body of the door that says no link reaches a node any more.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn node_gone(
    this_: *const *mut c_void,
    node: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        if node.is_null() {
            return NULL;
        }
        let node = node_of(&*node);
        if bound(&state) {
            return INVALID;
        }
        found(state.endpoint.node_gone(node, now_ms))
    })
}

/// The body of the door that gives up a message sent.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn cancel(this_: *const *mut c_void, message: u32, reason: u64) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        found(state.endpoint.cancel(message, reason))
    })
}

/// The body of the door that gives up a message being received.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn cancel_received(
    this_: *const *mut c_void,
    id: u64,
    sender: *const u64,
    reason: u64,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        let sender = (!sender.is_null()).then(|| *sender);
        let now_ms = now_of(&state, now_ms);
        found(state.endpoint.cancel_received(id, sender, reason, now_ms))
    })
}

/// The body of the door that lets what waited for a time happen.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn poll(this_: *const *mut c_void, now_ms: u64) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        if bound(&state) {
            return INVALID;
        }
        state.endpoint.poll(now_ms);
        OK
    })
}

/// The body of the door that says when the endpoint next has something to do.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn get_next_due(this_: *const *mut c_void, out: *mut u64) -> ZResult {
    guarded(|| {
        let Some(state) = state_of(this_) else {
            return NULL;
        };
        if out.is_null() {
            return NULL;
        }
        match state.endpoint.next_due_ms() {
            Some(due) => {
                *out = due;
                OK
            }
            None => NOT_FOUND,
        }
    })
}

/// The body of the door that writes the sample to put next.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn next_put(this_: *const *mut c_void, out: *mut zext_transfer_put_t) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_transfer_put_t::default());
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        if bound(&state) {
            return INVALID;
        }
        let State {
            endpoint, sample, ..
        } = &mut *state;
        match endpoint.pending(sample) {
            Some(put) => {
                out.put(&put_of(&put));
                OK
            }
            None => NOT_FOUND,
        }
    })
}

/// The body of the door that says what came of the sample last written.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn settle(
    this_: *const *mut c_void,
    outcome: zext_transfer_put_outcome_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        let outcome = match outcome {
            ZEXT_TRANSFER_PUT_SENT => Outcome::Sent,
            ZEXT_TRANSFER_PUT_UNREACHABLE => Outcome::Unreachable,
            ZEXT_TRANSFER_PUT_LATER => Outcome::Later,
            _ => return INVALID,
        };
        if bound(&state) {
            return INVALID;
        }
        state.endpoint.settle(outcome, now_ms);
        OK
    })
}

/// The body of the door that writes what the endpoint counted.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn get_counts(
    this_: *const *mut c_void,
    out: *mut zext_transfer_endpoint_counts_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(state) = state_of(this_) else {
            return NULL;
        };
        out.put(&zext_transfer_endpoint_counts_t {
            other_answers: state.endpoint.other_answers(),
            ..zext_transfer_endpoint_counts_t::default()
        });
        OK
    })
}

/// The body of the door that writes what came of a message since the last event.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn next_event(
    this_: *const *mut c_void,
    out: *mut zext_transfer_endpoint_event_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        // One event, written field by field: each way an event is told says only its own.
        let mut told = zext_transfer_endpoint_event_t::default();
        out.put(&told);
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        let Some(event) = state.endpoint.next_event() else {
            return NOT_FOUND;
        };
        match event {
            Event::Offered { place, offer, asks } => {
                told.say_held(ZEXT_TRANSFER_EVENT_OFFERED, place, &offer, asks);
            }
            Event::Received { place, offer, asks } => {
                let whole = state.endpoint.whole(place).unwrap_or(&[]);
                told.say_held(ZEXT_TRANSFER_EVENT_RECEIVED, place, &offer, asks);
                told.whole = whole.as_ptr();
                told.whole_len = whole.len();
            }
            Event::Failed {
                offer,
                why,
                reason,
                bytes,
            } => {
                told.kind = ZEXT_TRANSFER_EVENT_FAILED;
                told.say(&offer);
                told.failure = failure_of(why);
                told.bytes = bytes;
                if let Some(reason) = reason {
                    told.reason = reason;
                    told.has |= ZEXT_TRANSFER_HAS_REASON;
                }
            }
            Event::ReceiverEnded {
                message,
                receiver,
                end,
                result,
                answer,
            } => {
                told.kind = ZEXT_TRANSFER_EVENT_RECEIVER_ENDED;
                told.message = message;
                told.receiver = receiver;
                told.end = end_of(end);
                told.answer = answer.map_or(ZEXT_TRANSFER_ANSWER_NONE, answer_of);
                if let Some(result) = result {
                    told.result = result;
                    told.has |= ZEXT_TRANSFER_HAS_RESULT;
                }
            }
            Event::Over { message } => {
                told.kind = ZEXT_TRANSFER_EVENT_OVER;
                told.message = message;
            }
        }
        out.put(&told);
        OK
    })
}

/// The body of the door that is the program's word on a transfer offered.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn admit(
    this_: *const *mut c_void,
    place: u32,
    answer: zext_transfer_answer_t,
    room: u64,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        let Some(admission) = admission_of(answer, room) else {
            return INVALID;
        };
        let Ok(place) = usize::try_from(place) else {
            return NOT_FOUND;
        };
        let now_ms = now_of(&state, now_ms);
        found(state.endpoint.admit(place, admission, now_ms))
    })
}

/// The body of the door that is the program's word on a message received whole.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn judge(
    this_: *const *mut c_void,
    place: u32,
    reason: zext_transfer_abort_reason_t,
    stated: u64,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        let named = |reason| state.endpoint.reason(reason);
        let Some(verdict) = verdict_of(reason, stated, named) else {
            return INVALID;
        };
        let Ok(place) = usize::try_from(place) else {
            return NOT_FOUND;
        };
        let now_ms = now_of(&state, now_ms);
        match state.endpoint.judge(place, verdict, now_ms) {
            Ok(()) => OK,
            Err(Unjudged::NotJudging) => NOT_FOUND,
            Err(Unjudged::Unwritable) => INVALID,
        }
    })
}

/// The body of the door that gives back a message received whole.
///
/// # Safety
/// As the door's: `this_` is null or an endpoint's handle word, and each pointer is as the door
/// states it.
pub(super) unsafe fn give_back(this_: *const *mut c_void, place: u32, now_ms: u64) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return NULL;
        };
        let Ok(place) = usize::try_from(place) else {
            return NOT_FOUND;
        };
        let now_ms = now_of(&state, now_ms);
        found(state.endpoint.give_back(place, now_ms))
    })
}

/// What the program says of a transfer offered, by its C answer; `None` for none.
fn admission_of(answer: zext_transfer_answer_t, room: u64) -> Option<Admission> {
    let refusal = match answer {
        ZEXT_TRANSFER_ANSWER_ACCEPTED => return Some(Admission::Take),
        ZEXT_TRANSFER_ANSWER_NO_ROOM => Refusal::NoRoom { room },
        ZEXT_TRANSFER_ANSWER_BUSY => Refusal::Busy,
        ZEXT_TRANSFER_ANSWER_UNSUPPORTED => Refusal::Unsupported,
        ZEXT_TRANSFER_ANSWER_INVALID_SIZE => Refusal::InvalidSize,
        ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER => Refusal::InvalidParameter,
        // An answer to an end, which no offer is answered with.
        ZEXT_TRANSFER_ANSWER_NOT_HELD => return None,
        _ => return None,
    };
    Some(Admission::Refuse(refusal))
}

/// What the program says of a message it judges, by its C reason, whose value in the protocol is
/// `value`'s, or `stated` where the program states one; `None` for no reason there is, or one the
/// protocol names no value for.
fn verdict_of(
    reason: zext_transfer_abort_reason_t,
    stated: u64,
    value: impl FnOnce(AbortReason) -> Option<u64>,
) -> Option<Verdict> {
    let reason = match reason {
        ZEXT_TRANSFER_ABORT_REASON_NONE => return Some(Verdict::Keep),
        ZEXT_TRANSFER_ABORT_REASON_BROKEN => AbortReason::Broken,
        ZEXT_TRANSFER_ABORT_REASON_LEASE => AbortReason::Lease,
        ZEXT_TRANSFER_ABORT_REASON_GONE => AbortReason::Gone,
        ZEXT_TRANSFER_ABORT_REASON_STATED => return Some(Verdict::Reject(stated)),
        _ => return None,
    };
    value(reason).map(Verdict::Reject)
}

#[cfg(test)]
mod tests {
    use super::super::free_held;
    use super::super::tests::{PLACE_BYTES, PROTOCOL};
    use super::*;

    /// A shape of one message, one receiver and one place, and options that send at once.
    fn asked() -> (
        zext_transfer_endpoint_shape_t,
        zext_transfer_endpoint_options_t,
    ) {
        let shape = zext_transfer_endpoint_shape_t {
            messages: 1,
            receivers: 1,
            places: 1,
            place_bytes: PLACE_BYTES,
            ..zext_transfer_endpoint_shape_t::default()
        };
        let options = zext_transfer_endpoint_options_t {
            me: 1,
            piece_bytes: 10,
            continues: 1,
            ..zext_transfer_endpoint_options_t::default()
        };
        (shape, options)
    }

    /// An endpoint made over the program's storage takes a message, writes the offer it owes into
    /// the program's struct from its own sample area, and is let go of before the storage it
    /// borrows. Turned red by an endpoint that keeps a borrow the drop outlives, or a put of a
    /// sample area that is not the endpoint's.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn an_endpoint_over_the_programs_storage_owes_the_offer_of_its_message() {
        let (shape, options) = asked();
        let message = [7u8; 30];
        let to = zext_transfer_recipient_t {
            number: 2,
            node: z_id_t { id: [2; 16] },
        };
        let mut bytes = 0;
        let mut word: *mut c_void = core::ptr::null_mut();
        let mut put = zext_transfer_put_t::default();
        // SAFETY: every pointer is a live local's, the storage and the message outlive the
        // endpoint, and its handle is let go of once.
        unsafe {
            assert_eq!(storage_size(&shape, &mut bytes), OK);
            assert_eq!(bytes, PLACE_BYTES);
            let mut storage = vec![0u8; bytes];
            let made = new_in(
                &mut word,
                storage.as_mut_ptr(),
                storage.len(),
                &shape,
                PROTOCOL.as_ptr().cast(),
                &options,
                core::ptr::null_mut(),
            );
            assert_eq!(made, OK);
            assert_eq!(poll(&word, 0), OK);
            assert_eq!(next_put(&word, &mut put), NOT_FOUND, "nothing is sent yet");
            let sent = send_message(
                &word,
                (message.as_ptr(), message.len()),
                5,
                (&to, 1),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
            assert_eq!(sent, OK);
            assert_eq!(next_put(&word, &mut put), OK);
            assert_eq!(put.kind, ZEXT_TRANSFER_CLASS_OFFER);
            assert_eq!(bytes_arg(put.bytes, put.len).first(), Some(&1), "its op");
            free_held::<State>(word);
        }
    }

    /// Storage shorter than the shape takes makes no endpoint and leaves the gravestone. Turned
    /// red by a length not compared, or a refusal that leaves the word as it was.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn short_storage_makes_no_endpoint() {
        let (shape, options) = asked();
        let mut storage = [0u8; PLACE_BYTES - 1];
        let mut word: *mut c_void = core::ptr::NonNull::<c_void>::dangling().as_ptr();
        // SAFETY: every pointer is a live local's, and the word is written before it is read.
        unsafe {
            let made = new_in(
                &mut word,
                storage.as_mut_ptr(),
                storage.len(),
                &shape,
                PROTOCOL.as_ptr().cast(),
                &options,
                core::ptr::null_mut(),
            );
            assert_eq!(made, INVALID);
            assert!(word.is_null());
        }
    }

    /// The doors read the structs the program sized and answer the gravestone as a null argument,
    /// the put written then holding no sample. Turned red by a door that reads through the
    /// gravestone, or one that leaves the program's struct as it was.
    #[test]
    fn a_door_of_the_gravestone_answers_null_and_writes_no_sample() {
        let (shape, _) = asked();
        let gravestone: *mut c_void = core::ptr::null_mut();
        let mut bytes = 0;
        let mut due = 9;
        let mut put = zext_transfer_put_t {
            len: 4,
            ..zext_transfer_put_t::default()
        };
        // SAFETY: every pointer is a live local's, and the word's value is null.
        unsafe {
            assert_eq!(storage_size(&shape, &mut bytes), OK);
            assert_eq!(poll(&gravestone, 0), NULL);
            assert_eq!(get_next_due(&gravestone, &mut due), NULL);
            assert_eq!(next_put(&gravestone, &mut put), NULL);
        }
        assert_eq!((bytes, due, put.len), (PLACE_BYTES, 9, 0));
        assert!(put.bytes.is_null());
    }
}
