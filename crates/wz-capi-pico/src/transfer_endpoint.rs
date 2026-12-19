// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_transfer_endpoint_*`: a node that sends and receives messages larger than a sample by a
//! transfer protocol, from C. The protocol is a description the program hands over as JSON text;
//! the endpoint answers offers, cuts and joins pieces and keeps the protocol's times, and the
//! program carries its samples: it hands the endpoint each sample of a channel's key it receives,
//! and puts each sample the endpoint owes where the endpoint says (`zext/transfer_endpoint.h`).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface. The endpoint is [`wz_app_frame::transfer_endpoint`]'s, over the
//! session core's three machines of the procedure; this file is the pico ABI's names, result codes
//! and ownership around it.
//!
//! Nothing is allocated per sample or per message: the parsed protocol, the slots of the messages
//! sent and received and the area a sample is written into are allocated once, when the endpoint
//! is made, and the messages received lie in storage the program lends. The time is the program's,
//! handed to each door that moves one in milliseconds of a clock it chooses.
//!
//! An endpoint may instead be bound to a session (`binding`, in a build with the doors it is made
//! of), which then carries its samples and keeps its time; the doors that hand it either are
//! refused on it.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use wz_app_frame::e2e_profile::DocError;
use wz_app_frame::transfer_endpoint::{
    Admission, End, Endpoint, Event, Failure, NewRefused, Node, Offer, Options, Outcome, Parts,
    Put, Receiver, Refusal, SendRefused, Unjudged, Verdict,
};
use wz_app_frame::transfer_message::{AbortReason, Class, OfferResult, To};
use wz_app_frame::transfer_protocol::TransferProtocol;
use wz_host_sync::MutexGuard;
use wz_session_core::sentence;

use crate::abi::z_owned_string_t;
use crate::e2e::{
    adopt_in, behind, bytes_arg, clear_refusal, free_held, locked, utf8_arg, write_refusal,
};
use crate::ffi::{guard_val, guarded};
use crate::option_defaults::{preset, write_defaults, Defaults};
use crate::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_PAYLOAD_WIRE, ZEXT_ERR_UNSUPPORTED, Z_EINVAL,
    Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK,
};
use crate::sized::{Out, SizedOut};
use crate::zid::z_id_t;

#[cfg(all(
    feature = "publication-options",
    feature = "link-peer",
    feature = "connectivity"
))]
// The path is named because `wz-capi-pico-ext` takes this file in by `#[path]`, which makes its
// own modules resolve beside it rather than under `transfer_endpoint/`: rustfmt follows every
// module whatever its `cfg`, so without the name it looks for a file that is not there.
#[path = "transfer_endpoint/binding.rs"]
mod binding;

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
pub type zext_transfer_event_kind_t = u8;
/// No event: what a door that found none leaves.
pub const ZEXT_TRANSFER_EVENT_NONE: zext_transfer_event_kind_t = 0;
/// A message was received whole; see the event's `asks`.
pub const ZEXT_TRANSFER_EVENT_RECEIVED: zext_transfer_event_kind_t = 1;
/// A message being received never became whole.
pub const ZEXT_TRANSFER_EVENT_FAILED: zext_transfer_event_kind_t = 2;
/// A message sent is over for one of its receivers.
pub const ZEXT_TRANSFER_EVENT_RECEIVER_ENDED: zext_transfer_event_kind_t = 3;
/// A message sent is over for every receiver, and its bytes are the program's again.
pub const ZEXT_TRANSFER_EVENT_OVER: zext_transfer_event_kind_t = 4;
/// A transfer is offered and holds `place`; see the event's `asks`.
pub const ZEXT_TRANSFER_EVENT_OFFERED: zext_transfer_event_kind_t = 5;

/// How a receiver of a message sent came out.
pub type zext_transfer_end_t = u8;
pub const ZEXT_TRANSFER_END_RELEASED: zext_transfer_end_t = 0;
pub const ZEXT_TRANSFER_END_SENT: zext_transfer_end_t = 1;
pub const ZEXT_TRANSFER_END_UNCONFIRMED: zext_transfer_end_t = 2;
pub const ZEXT_TRANSFER_END_REFUSED: zext_transfer_end_t = 3;
pub const ZEXT_TRANSFER_END_UNANSWERED: zext_transfer_end_t = 4;
pub const ZEXT_TRANSFER_END_ABORTED: zext_transfer_end_t = 5;
pub const ZEXT_TRANSFER_END_GONE: zext_transfer_end_t = 6;
pub const ZEXT_TRANSFER_END_CANCELLED: zext_transfer_end_t = 7;
/// Nothing it was owed could be put for as long as the endpoint allows.
pub const ZEXT_TRANSFER_END_STALLED: zext_transfer_end_t = 8;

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

/// Which numbers of an event a message said (`zext_transfer_endpoint_event_t`'s has).
pub type zext_transfer_has_t = u8;
pub const ZEXT_TRANSFER_HAS_SENDER: zext_transfer_has_t = 1;
pub const ZEXT_TRANSFER_HAS_TARGET: zext_transfer_has_t = 2;
pub const ZEXT_TRANSFER_HAS_TOTAL: zext_transfer_has_t = 4;
pub const ZEXT_TRANSFER_HAS_REASON: zext_transfer_has_t = 8;
pub const ZEXT_TRANSFER_HAS_RESULT: zext_transfer_has_t = 16;
pub const ZEXT_TRANSFER_HAS_KEY: zext_transfer_has_t = 32;

/// An owned endpoint: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_transfer_endpoint_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned endpoint: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_transfer_endpoint_t {
    pub(crate) handle: *mut c_void,
}

/// A moved endpoint (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_transfer_endpoint_t {
    pub(crate) _this: zext_owned_transfer_endpoint_t,
}

/// How much an endpoint holds at once, sized by the program (`crate::sized_in`).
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
unsafe impl crate::sized_in::SizedIn for zext_transfer_endpoint_shape_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// How an endpoint conducts its transfers, sized by the program (`crate::sized_options`): 104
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
    /// Nonzero: the program judges each transfer offered that there is room for, told
    /// `ZEXT_TRANSFER_EVENT_OFFERED` and answering with `zext_transfer_endpoint_admit`. 0: every
    /// one is taken.
    pub decides: u32,
    /// How long the program has to judge a transfer offered before its sender is told the
    /// receiver is busy; 0 the default, 500.
    pub decide_ms: u32,
    /// Nonzero: the program judges each message received whole, told
    /// `ZEXT_TRANSFER_EVENT_RECEIVED` that asks and answering with `zext_transfer_endpoint_judge`.
    /// 0: every one is kept.
    pub judges: u32,
    /// How long the program has to judge a message before it is given up and its sender told the
    /// reason `lease`; 0 the default, 500.
    pub judge_ms: u32,
    /// Nonzero: `first` goes on from the ids an endpoint this node had before sent under, and it
    /// sends at once. 0: it puts nothing of what it sends, and takes nothing it hears for an answer
    /// to it, for three times `lease_ms` since it is first told the time.
    pub continues: u32,
    /// Zero.
    pub reserved: u32,
}

// The C header's layout, with no padding, on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_transfer_endpoint_options_t, me) == 8);
    assert!(offset_of!(zext_transfer_endpoint_options_t, first) == 24);
    assert!(offset_of!(zext_transfer_endpoint_options_t, piece_bytes) == 32);
    assert!(offset_of!(zext_transfer_endpoint_options_t, linger_ms) == 68);
    assert!(offset_of!(zext_transfer_endpoint_options_t, put_bytes) == 72);
    assert!(offset_of!(zext_transfer_endpoint_options_t, decides) == 80);
    assert!(offset_of!(zext_transfer_endpoint_options_t, judges) == 88);
    assert!(offset_of!(zext_transfer_endpoint_options_t, continues) == 96);
    assert!(size_of::<zext_transfer_endpoint_options_t>() == 104);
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
            decides: 0,
            decide_ms: DECIDE_MS,
            judges: 0,
            judge_ms: JUDGE_MS,
            continues: 0,
            reserved: 0,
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
unsafe impl crate::sized_in::SizedIn for zext_transfer_endpoint_options_t {
    // `put_bytes` and what follows it came later.
    const BASE: usize = core::mem::offset_of!(Self, put_bytes);
}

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

/// A sample to put, written into a struct the program sized (`crate::sized`).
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
    pub reserved: [u8; 5],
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
    assert!(size_of::<zext_transfer_put_t>() == 4 * W + 24);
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
            reserved: [0; 5],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_transfer_put_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What came of a message, written into a struct the program sized (`crate::sized`): 112 bytes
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
    /// The id of the transfer received; 0 for a protocol that states none.
    pub id: u64,
    /// The number its sender is known by, when a message said it.
    pub sender: u64,
    /// The number of the message it moved, when a message said it.
    pub target: u64,
    /// The bytes it moved, when a message said it.
    pub total: u64,
    /// The reason its sender gave a transfer up for, when it said one.
    pub reason: u64,
    /// How many bytes of a message that failed had arrived.
    pub bytes: u64,
    /// The number of the receiver a message sent is over for.
    pub receiver: u64,
    /// What that receiver last said of it, when it said something.
    pub result: u64,
    /// The message sent, by the number its send gave it.
    pub message: u32,
    /// The place a message received whole lies in, until it is given back.
    pub place: u32,
    /// A `ZEXT_TRANSFER_EVENT_*`.
    pub kind: zext_transfer_event_kind_t,
    /// For `ZEXT_TRANSFER_EVENT_RECEIVER_ENDED`, a `ZEXT_TRANSFER_END_*`.
    pub end: zext_transfer_end_t,
    /// For `ZEXT_TRANSFER_EVENT_FAILED`, a `ZEXT_TRANSFER_FAILURE_*`.
    pub failure: zext_transfer_failure_t,
    /// The `ZEXT_TRANSFER_HAS_*` bits of the numbers a message said.
    pub has: zext_transfer_has_t,
    /// For `ZEXT_TRANSFER_EVENT_RECEIVER_ENDED`, the `ZEXT_TRANSFER_ANSWER_*` of the receiver's
    /// answer to the offer.
    pub answer: zext_transfer_answer_t,
    /// For `ZEXT_TRANSFER_EVENT_OFFERED`, 1 when the program is to take or refuse the transfer
    /// with `zext_transfer_endpoint_admit`; 0 for one of a protocol with no offer, which opened
    /// with its first piece, is received, and is given up with
    /// `zext_transfer_endpoint_cancel_received`. For `ZEXT_TRANSFER_EVENT_RECEIVED`, 1 when the
    /// program is to keep or reject the message with `zext_transfer_endpoint_judge`, which it does
    /// not give back until then.
    pub asks: u8,
    pub reserved: [u8; 2],
    /// The message received whole, in the program's storage until it is given back; null for
    /// another event.
    pub whole: *const u8,
    /// The length of `whole`.
    pub whole_len: usize,
    /// The key of the instance of the message received, when a message said it.
    pub key: u64,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_transfer_endpoint_event_t, id) == 8);
    assert!(offset_of!(zext_transfer_endpoint_event_t, result) == 64);
    assert!(offset_of!(zext_transfer_endpoint_event_t, message) == 72);
    assert!(offset_of!(zext_transfer_endpoint_event_t, place) == 76);
    assert!(offset_of!(zext_transfer_endpoint_event_t, kind) == 80);
    assert!(offset_of!(zext_transfer_endpoint_event_t, has) == 83);
    assert!(offset_of!(zext_transfer_endpoint_event_t, answer) == 84);
    assert!(offset_of!(zext_transfer_endpoint_event_t, asks) == 85);
    assert!(offset_of!(zext_transfer_endpoint_event_t, reserved) == 86);
    assert!(offset_of!(zext_transfer_endpoint_event_t, whole) == 88);
    assert!(offset_of!(zext_transfer_endpoint_event_t, whole_len) == 88 + W);
    assert!(offset_of!(zext_transfer_endpoint_event_t, key) == 88 + 2 * W);
    assert!(size_of::<zext_transfer_endpoint_event_t>() == 96 + 2 * W);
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
            has: 0,
            answer: ZEXT_TRANSFER_ANSWER_NONE,
            asks: 0,
            reserved: [0; 2],
            whole: core::ptr::null(),
            whole_len: 0,
            key: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_transfer_endpoint_event_t {
    const BASE: usize = core::mem::offset_of!(Self, key);
}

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
        kind: zext_transfer_event_kind_t,
        place: usize,
        offer: &Offer,
        asks: bool,
    ) {
        self.kind = kind;
        self.place = u32::try_from(place).unwrap_or(u32::MAX);
        self.asks = u8::from(asks);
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
fn end_of(end: End) -> zext_transfer_end_t {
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
fn node_of(zid: &z_id_t) -> Node {
    Node::from_le_bytes(zid.id)
}

/// The zenoh id of a node the endpoint hands back.
fn zid_of(node: Node) -> z_id_t {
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
fn refused_send(why: SendRefused) -> &'static str {
    match why {
        SendRefused::Empty => "the message has no bytes",
        SendRefused::TooLarge => "the message has more bytes than the protocol moves",
        SendRefused::NoReceiver => "the message goes to no receiver",
        SendRefused::SameReceiver => "one receiver is named twice",
        SendRefused::NoRoom => "the endpoint holds no more messages or receivers at once",
        SendRefused::Unwritable => "a number of the message does not fit its place in the protocol",
        SendRefused::Key => {
            "a key is named and the protocol has no place for one, or the other way"
        }
    }
}

/// What the endpoint borrows for as long as it lives: made once, when the endpoint is, and let go
/// once, after it.
struct Held(*mut Parts<'static>);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: made by `Box::into_raw` in `read_parts` and let go once, here; the endpoint that
        // borrowed it is a field `State` declares before this one, dropped first.
        unsafe { Box::from_raw(self.0) }.release();
    }
}

impl Held {
    /// The protocol, for as long as the endpoint lives.
    fn protocol(&self) -> &TransferProtocol {
        // SAFETY: made in `read_parts` and let go only by the drop; nothing writes it.
        unsafe { &(*self.0).protocol }
    }
}

struct State {
    /// The session the endpoint is bound to; undone before the endpoint is let go.
    #[cfg(all(
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    ))]
    bound: Option<binding::Bound>,
    /// Declared before what it borrows, so it is dropped first.
    endpoint: Endpoint<'static, 'static>,
    /// The area a sample is written into, as long as the longest the endpoint puts.
    sample: Vec<u8>,
    /// The receivers of the message being sent, as the endpoint reads them: room for every
    /// receiver the shape holds, so a send allocates nothing.
    to: Vec<Receiver>,
    /// The receivers the shape holds.
    receivers: usize,
    held: Held,
}

/// Whether the endpoint is bound to a session, whose samples, puts and time are then its own.
fn bound(state: &State) -> bool {
    #[cfg(all(
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    ))]
    {
        state.bound.is_some()
    }
    #[cfg(not(all(
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    )))]
    {
        let _ = state;
        false
    }
}

/// The time a door handed `now_ms` acts at: the binding's clock's for an endpoint bound to a
/// session, which keeps its own time.
fn now_of(state: &State, now_ms: u64) -> u64 {
    #[cfg(all(
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    ))]
    {
        state.bound.as_ref().map_or(now_ms, binding::Bound::now_ms)
    }
    #[cfg(not(all(
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    )))]
    {
        let _ = state;
        now_ms
    }
}

/// The state behind a loaned endpoint, locked; `None` for null and the gravestone. One body, which
/// every door that only acts on the state begins with.
///
/// # Safety
/// `this_` is null or a loaned endpoint, which outlives the guard.
#[inline(never)]
unsafe fn state_of<'a>(
    this_: *const zext_loaned_transfer_endpoint_t,
) -> Option<MutexGuard<'a, State>> {
    Some(locked(behind::<State>(word(this_))?))
}

/// The code of a door that names a thing: whether it was there.
fn found(is_there: bool) -> ZResult {
    if is_there {
        Z_OK
    } else {
        ZEXT_ERR_NOT_FOUND
    }
}

/// The handle word of a loaned endpoint.
fn word(this_: *const zext_loaned_transfer_endpoint_t) -> *const *mut c_void {
    this_.cast::<*mut c_void>()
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

/// The bytes of storage an endpoint of `shape` takes, written to `out`: the messages it
/// receives at once times the longest of them.
///
/// Returns `Z_ERR_NULL` for a null `shape` or `out`; `Z_EINVAL` for a `struct_size` short of the
/// struct, a size past what one object may span, or more places or messages than a 32-bit number
/// counts; `Z_OK` otherwise.
///
/// # Safety
/// `shape` is null or a struct of `struct_size` readable bytes; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_storage_size(
    shape: *const zext_transfer_endpoint_shape_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        let shape = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        match storage_of(&shape) {
            Some(bytes) => {
                *out = bytes;
                Z_OK
            }
            None => Z_EINVAL,
        }
    })
}

/// The defaults [`zext_transfer_endpoint_options_default`] writes: those of the endpoint.
static ENDPOINT_DEFAULTS: Defaults =
    Defaults::sized::<zext_transfer_endpoint_options_t>(crate::option_defaults::image!(&[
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
    ]));

/// Fill in the default endpoint options: known by 0, ids counted from 1, pieces as long as a sample
/// of 1400 bytes carries, a receiver none of whose puts is taken for 500 ms given up, an answer
/// awaited a second and asked for three times, a busy receiver asked again three times after
/// 100 ms to a second, a silent transfer received given up after five seconds and a place named
/// five seconds after its message is given back.
///
/// # Safety
/// `this_` is null or holds `struct_size` writable bytes, which the defaults go no further than
/// (`crate::option_defaults::write_defaults`).
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_options_default(
    this_: *mut zext_transfer_endpoint_options_t,
) {
    // SAFETY: the caller's.
    unsafe { write_defaults(this_.cast(), &ENDPOINT_DEFAULTS) };
}

/// The options `options` states (null: the defaults) as the endpoint takes them;
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, so a later field can take those bytes without
/// a program's stray byte meaning it.
///
/// # Safety
/// `options` is null or a struct of its `struct_size`.
unsafe fn endpoint_options(
    options: *const zext_transfer_endpoint_options_t,
) -> Result<Options, ZResult> {
    let options = if options.is_null() {
        zext_transfer_endpoint_options_t::default()
    } else {
        crate::sized_in::read_in(options)?
    };
    if options.reserved_size.iter().any(|byte| *byte != 0) || options.reserved != 0 {
        return Err(ZEXT_ERR_UNSUPPORTED);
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

/// An endpoint of the transfer protocol `protocol_json` describes, holding as much at once as
/// `shape` says, the messages it receives in the `len` bytes at `storage`, made as `options` says
/// (null: the defaults). `this_` holds the gravestone on every error; `refusal` may be null, and
/// when it is not it holds the gravestone on success and, on `Z_ERR_CONFIG_INVALID_VALUE`, the reason.
///
/// Returns `Z_ERR_NULL` for a null `this_` or `protocol_json`, or a null `storage` where the shape
/// takes some; `Z_EINVAL` for text that is not UTF-8, a `struct_size` short of its struct, a shape
/// `zext_transfer_endpoint_storage_size` refuses, or a storage shorter than it says;
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte of the options set; `Z_ERR_CONFIG_INVALID_VALUE` for a
/// protocol refused, one with no piece, a `piece_bytes` longer than a piece can be or other than
/// the size the protocol states, a `put_bytes` shorter than a message of the protocol, an
/// `end_ms` times `ends` past a `lease_ms` not 0, or a `decide_ms` or `judge_ms` the program
/// judges by past it; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or writable; `storage` is null or writable for `len` bytes, left to the
/// endpoint until it is dropped; `shape` and `options` are null or structs of their `struct_size`;
/// `protocol_json` is null or a NUL-terminated C string; `refusal` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_new_in(
    this_: *mut zext_owned_transfer_endpoint_t,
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
            return Z_ERR_NULL;
        }
        (*this_).handle = core::ptr::null_mut();
        if protocol_json.is_null() {
            return Z_ERR_NULL;
        }
        let shape: zext_transfer_endpoint_shape_t = match crate::sized_in::read_in(shape) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        let options = match endpoint_options(options) {
            Ok(options) => options,
            Err(code) => return code,
        };
        let Some(need) = storage_of(&shape) else {
            return Z_EINVAL;
        };
        if need != 0 && storage.is_null() {
            return Z_ERR_NULL;
        }
        if len < need {
            return Z_EINVAL;
        }
        let Some(text) = utf8_arg(protocol_json) else {
            return Z_EINVAL;
        };
        let Some(held) = read_parts(text, &shape, refusal) else {
            return Z_ERR_CONFIG_INVALID_VALUE;
        };
        let room = if need == 0 {
            &mut []
        } else {
            core::slice::from_raw_parts_mut(storage, need)
        };
        match made(held, room, options, shape.receivers) {
            Ok(handle) => {
                (*this_).handle = handle;
                Z_OK
            }
            Err(why) => {
                refuse_endpoint(refusal, why);
                Z_ERR_CONFIG_INVALID_VALUE
            }
        }
    })
}

/// What an endpoint of the protocol `text` describes borrows, with the slots of `shape`, or `None`
/// with the reason in `refusal`. Out of line, so the parse's answer, its refusal among them, is in a
/// frame of its own and not beside the endpoint made after it.
///
/// # Safety
/// `refusal` is null or writable.
#[inline(never)]
unsafe fn read_parts(
    text: &str,
    shape: &zext_transfer_endpoint_shape_t,
    refusal: *mut z_owned_string_t,
) -> Option<Held> {
    match Parts::read(text, shape.messages, shape.receivers, shape.places) {
        Ok(parts) => Some(Held(Box::into_raw(parts))),
        Err(why) => {
            refuse_protocol(refusal, &why);
            None
        }
    }
}

/// Tell `refusal` why the protocol is refused, in a frame only a refusal takes.
///
/// # Safety
/// `refusal` is null or writable.
#[cold]
#[inline(never)]
unsafe fn refuse_protocol(refusal: *mut z_owned_string_t, why: &DocError) {
    write_refusal(refusal, &sentence!["transfer protocol: ", why]);
}

/// The endpoint of the protocol `held` keeps, receiving in `room` as `options` says, boxed with
/// the rest of its state behind a handle word, or why none is made. The box is taken once the
/// protocol is judged fit, and the endpoint and each other part written in it where it stays
/// (`adopt_in`), so none of them is a value whole in a frame on its way there.
// `held`'s protocol and slots are the endpoint's until `Held` frees them, after the endpoint is
// dropped; `room` is the program's, lent until the drop.
#[inline(never)]
fn made(
    held: Held,
    room: &'static mut [u8],
    options: Options,
    receivers: usize,
) -> Result<*mut c_void, NewRefused> {
    // SAFETY: the parts were made in `read_parts` and are let go by the drop of `held` alone, after
    // the endpoint that borrows them.
    let (plan, storage) = unsafe { (*held.0).lend(room) };
    let admitted = Endpoint::fit(plan, options, storage)?;
    // SAFETY: each field of the state is written once, at the place `adopt_in` hands, before it
    // returns.
    let handle = unsafe {
        adopt_in(|state: *mut State| {
            let endpoint = Endpoint::new_in(
                &mut *addr_of_mut!((*state).endpoint)
                    .cast::<MaybeUninit<Endpoint<'static, 'static>>>(),
                admitted,
            );
            let sample = vec![0; endpoint.sample_bytes()];
            addr_of_mut!((*state).sample).write(sample);
            addr_of_mut!((*state).to).write(Vec::with_capacity(receivers));
            addr_of_mut!((*state).receivers).write(receivers);
            addr_of_mut!((*state).held).write(held);
            #[cfg(all(
                feature = "publication-options",
                feature = "link-peer",
                feature = "connectivity"
            ))]
            addr_of_mut!((*state).bound).write(None);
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
        NewRefused::NoPiece => "transfer protocol: no class of its messages is a piece",
        NewRefused::NoPieceBytes => {
            "options: piece_bytes is 0, and nothing bounds the size of a piece"
        }
        NewRefused::PieceBytes => {
            "options: piece_bytes is more than a piece carries in a sample of put_bytes, or \
             other than the size the transfer protocol states"
        }
        NewRefused::PutBytes => {
            "options: put_bytes is less than a message of the transfer protocol, or a \
             piece's header"
        }
        // A `stall_ms`, `decide_ms` or `judge_ms` of 0 is read as the default.
        NewRefused::StallMs => "options: stall_ms is 0",
        NewRefused::DecideMs => "options: decide_ms is 0",
        NewRefused::JudgeMs => "options: judge_ms is 0",
        NewRefused::EndsPastLease => "options: end_ms times ends is more than lease_ms",
        NewRefused::JudgingPastLease => {
            "options: decide_ms or judge_ms, where the program judges, is more than lease_ms"
        }
    };
    write_refusal(refusal, text);
}

/// The place of the channel called `name` in the protocol's list, written to `out`: the
/// channel a sample of its key is received on and a put names.
///
/// Returns `Z_ERR_NULL` for a null endpoint, the gravestone, a null `name` or `out`; `Z_EINVAL` for
/// a name that is not UTF-8; `ZEXT_ERR_NOT_FOUND` for a name the protocol has no channel of, `out`
/// untouched; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `name` is null or a NUL-terminated C string; `out` is
/// null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_find_channel(
    this_: *const zext_loaned_transfer_endpoint_t,
    name: *const c_char,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if name.is_null() || out.is_null() {
            return Z_ERR_NULL;
        }
        let Some(name) = utf8_arg(name) else {
            return Z_EINVAL;
        };
        match state.held.protocol().channel(name) {
            Some(at) => {
                *out = at;
                Z_OK
            }
            None => ZEXT_ERR_NOT_FOUND,
        }
    })
}

/// Take `payload`, a sample received at `now_ms` on the key of the channel at `channel`, which
/// the node `from` put (null: a node the program does not know). An offer the endpoint has room
/// for is taken; one it has none for is answered busy.
///
/// Returns `Z_ERR_NULL` for a null endpoint, the gravestone or a null payload with a length;
/// `Z_EINVAL` for a channel the protocol does not have, or an endpoint bound to a session; `ZEXT_ERR_PAYLOAD_WIRE` for a payload that
/// is no message of the channel, nothing moved; `Z_OK` otherwise, a message for another node among
/// them.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `payload` is readable for `len` bytes; `from` is null
/// or a zenoh id.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_receive(
    this_: *const zext_loaned_transfer_endpoint_t,
    channel: usize,
    payload: *const u8,
    len: usize,
    from: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if payload.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let from = (!from.is_null()).then(|| node_of(&*from));
        if bound(&state) || channel >= state.held.protocol().channels().len() {
            return Z_EINVAL;
        }
        let payload = bytes_arg(payload, len);
        match state.endpoint.receive(channel, payload, from, now_ms) {
            Ok(()) => Z_OK,
            Err(_) => ZEXT_ERR_PAYLOAD_WIRE,
        }
    })
}

/// Send the `len` bytes at `message`, the message the protocol knows by `target`, to the `count`
/// receivers at `recipients`; `out_message` (may be null) receives the number its events name it
/// by. The endpoint reads the bytes until the event that says the message is over, or the drop.
/// `refusal` may be null; when it is not it holds the gravestone on success and the reason
/// otherwise. A protocol whose messages state a key sends with `zext_transfer_endpoint_send_keyed`.
///
/// Returns `Z_ERR_NULL` for a null endpoint, the gravestone, or a null message or recipients with a
/// length; `Z_EINVAL` for a message with no bytes or more than the protocol moves, no receiver, one
/// receiver named twice, a number that does not fit its place in the protocol, or a protocol whose
/// messages state a key; `Z_ERR_OVERFLOW` while the endpoint holds as many messages or receivers
/// as its shape does, or a protocol with no id moves the same message already; `Z_OK` otherwise.
/// Nothing is sent on a refusal.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `message` is readable for `len` bytes and left as it is
/// until the message is over; `recipients` is readable for `count` of them; `out_message` and
/// `refusal` are null or writable.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_transfer_endpoint_send(
    this_: *const zext_loaned_transfer_endpoint_t,
    message: *const u8,
    len: usize,
    target: u64,
    recipients: *const zext_transfer_recipient_t,
    count: usize,
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    let to = (recipients, count);
    send_message(
        this_,
        (message, len),
        target,
        None,
        to,
        out_message,
        refusal,
    )
}

/// `zext_transfer_endpoint_send` of the instance of the message `key` names, for a protocol whose
/// messages state a key: transfers of one target under two keys are two transfers, under way at
/// once.
///
/// Returns as `zext_transfer_endpoint_send` does, and `Z_EINVAL` for a protocol whose messages
/// state no key.
///
/// # Safety
/// As `zext_transfer_endpoint_send`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn zext_transfer_endpoint_send_keyed(
    this_: *const zext_loaned_transfer_endpoint_t,
    message: *const u8,
    len: usize,
    target: u64,
    key: u64,
    recipients: *const zext_transfer_recipient_t,
    count: usize,
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    let to = (recipients, count);
    send_message(
        this_,
        (message, len),
        target,
        Some(key),
        to,
        out_message,
        refusal,
    )
}

/// The two sends: `message` and `to` are a pointer and a count.
///
/// # Safety
/// As `zext_transfer_endpoint_send`.
unsafe fn send_message(
    this_: *const zext_loaned_transfer_endpoint_t,
    (message, len): (*const u8, usize),
    target: u64,
    key: Option<u64>,
    (recipients, count): (*const zext_transfer_recipient_t, usize),
    out_message: *mut u32,
    refusal: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        clear_refusal(refusal);
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if (message.is_null() && len != 0) || (recipients.is_null() && count != 0) {
            return Z_ERR_NULL;
        }
        let State {
            endpoint,
            to,
            receivers,
            ..
        } = &mut *state;
        if count > *receivers {
            write_refusal(refusal, refused_send(SendRefused::NoRoom));
            return Z_ERR_OVERFLOW;
        }
        let named = if count == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(recipients, count)
        };
        to.clear();
        to.extend(named.iter().map(|one| Receiver {
            number: one.number,
            node: node_of(&one.node),
        }));
        // The caller's: the bytes stay as they are until the message is over, which the endpoint
        // reads them until.
        let whole: &'static [u8] = bytes_arg(message, len);
        match endpoint.send(whole, target, key, to.as_slice()) {
            Ok(number) => {
                if !out_message.is_null() {
                    *out_message = number;
                }
                Z_OK
            }
            Err(why) => {
                write_refusal(refusal, refused_send(why));
                match why {
                    SendRefused::NoRoom => Z_ERR_OVERFLOW,
                    _ => Z_EINVAL,
                }
            }
        }
    })
}

/// No link reaches the node `node` names any more, at `now_ms`: every transfer with it is over at
/// once, as if it had given each up. A message being sent ends for each receiver there
/// (`ZEXT_TRANSFER_END_GONE`); a message being received from it fails
/// (`ZEXT_TRANSFER_FAILURE_GONE`), and its sender is told so where a link reaches it again.
///
/// Returns `Z_ERR_NULL` for a null endpoint, the gravestone or a null `node`; `Z_EINVAL` for an
/// endpoint bound to a session, whose session tells it; `ZEXT_ERR_NOT_FOUND` when no transfer was
/// with it; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `node` is null or a zenoh id.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_node_gone(
    this_: *const zext_loaned_transfer_endpoint_t,
    node: *const z_id_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if node.is_null() {
            return Z_ERR_NULL;
        }
        let node = node_of(&*node);
        if bound(&state) {
            return Z_EINVAL;
        }
        found(state.endpoint.node_gone(node, now_ms))
    })
}

/// Give up the message sent that its send numbered `message`, telling its receivers `reason`.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `ZEXT_ERR_NOT_FOUND` for no message
/// of that number, or one that is over; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_cancel(
    this_: *const zext_loaned_transfer_endpoint_t,
    message: u32,
    reason: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        found(state.endpoint.cancel(message, reason))
    })
}

/// Give up, at `now_ms`, the message being received in the transfer `id` of the sender known by
/// `*sender` (null: a transfer that names no sender), telling the sender `reason`. An endpoint
/// bound to a session acts at its binding's time, `now_ms` unread.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `ZEXT_ERR_NOT_FOUND` for no such
/// message being received; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `sender` is null or readable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_cancel_received(
    this_: *const zext_loaned_transfer_endpoint_t,
    id: u64,
    sender: *const u64,
    reason: u64,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        let sender = (!sender.is_null()).then(|| *sender);
        let now_ms = now_of(&state, now_ms);
        found(state.endpoint.cancel_received(id, sender, reason, now_ms))
    })
}

/// Let what waited for `now_ms` happen: an answer or a word on the end no longer awaited, a busy
/// receiver asked again, a silent transfer received given up, a place freed.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `Z_EINVAL` for an endpoint bound to
/// a session, which `zext_transfer_endpoint_drive` drives; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_poll(
    this_: *const zext_loaned_transfer_endpoint_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if bound(&state) {
            return Z_EINVAL;
        }
        state.endpoint.poll(now_ms);
        Z_OK
    })
}

/// When `zext_transfer_endpoint_poll` next has something to do, in the program's milliseconds,
/// written to `out`.
///
/// Returns `Z_ERR_NULL` for a null endpoint, the gravestone or a null `out`; `ZEXT_ERR_NOT_FOUND`
/// when nothing waits, `out` untouched; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_get_next_due(
    this_: *const zext_loaned_transfer_endpoint_t,
    out: *mut u64,
) -> ZResult {
    guarded(|| {
        let Some(state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        match state.endpoint.next_due_ms() {
            Some(due) => {
                *out = due;
                Z_OK
            }
            None => ZEXT_ERR_NOT_FOUND,
        }
    })
}

/// Write the sample to put next into `out`. It is the same one until
/// `zext_transfer_endpoint_settle` says what came of it, or what was received meanwhile makes it
/// needless.
///
/// Returns `Z_OK` with the sample; `ZEXT_ERR_NOT_FOUND` when there is none to put, `out` holding no
/// sample; `Z_ERR_NULL` for a null endpoint, the gravestone or a null `out`; `Z_EINVAL` for a
/// `struct_size` short of the struct, nothing written then, and for an endpoint bound to a session,
/// whose session takes its samples, `out` holding no sample.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_next_put(
    this_: *const zext_loaned_transfer_endpoint_t,
    out: *mut zext_transfer_put_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&zext_transfer_put_t::default());
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        if bound(&state) {
            return Z_EINVAL;
        }
        let State {
            endpoint, sample, ..
        } = &mut *state;
        match endpoint.pending(sample) {
            Some(put) => {
                out.put(&put_of(&put));
                Z_OK
            }
            None => ZEXT_ERR_NOT_FOUND,
        }
    })
}

/// Say, at `now_ms`, what came of the sample `zext_transfer_endpoint_next_put` last wrote:
/// `ZEXT_TRANSFER_PUT_SENT`, `ZEXT_TRANSFER_PUT_UNREACHABLE` or `ZEXT_TRANSFER_PUT_LATER`. Nothing
/// when no sample is owed.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `Z_EINVAL` for an endpoint bound
/// to a session, and for an outcome this library does not know, nothing moved; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_settle(
    this_: *const zext_loaned_transfer_endpoint_t,
    outcome: zext_transfer_put_outcome_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        let outcome = match outcome {
            ZEXT_TRANSFER_PUT_SENT => Outcome::Sent,
            ZEXT_TRANSFER_PUT_UNREACHABLE => Outcome::Unreachable,
            ZEXT_TRANSFER_PUT_LATER => Outcome::Later,
            _ => return Z_EINVAL,
        };
        if bound(&state) {
            return Z_EINVAL;
        }
        state.endpoint.settle(outcome, now_ms);
        Z_OK
    })
}

/// Write what came of a message since the last event into `out`: a message received whole,
/// which lies in the program's storage until it is given back, one that failed, a receiver of a
/// message sent come to its end, a message sent over.
///
/// Returns `Z_OK` with the event; `ZEXT_ERR_NOT_FOUND` when there is none, `out` holding
/// `ZEXT_TRANSFER_EVENT_NONE`; `Z_ERR_NULL` for a null endpoint, the gravestone or a null `out`;
/// `Z_EINVAL` for a `struct_size` short of the struct, nothing written then.
///
/// # Safety
/// `this_` is null or a loaned endpoint; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_next_event(
    this_: *const zext_loaned_transfer_endpoint_t,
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
            return Z_ERR_NULL;
        };
        let Some(event) = state.endpoint.next_event() else {
            return ZEXT_ERR_NOT_FOUND;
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
        Z_OK
    })
}

/// The program's word, at `now_ms`, on the transfer offered that holds `place`, which a
/// `ZEXT_TRANSFER_EVENT_OFFERED` that asks told: `ZEXT_TRANSFER_ANSWER_ACCEPTED` takes it; any other
/// answer refuses it with that answer, `room` the bytes there is room for with
/// `ZEXT_TRANSFER_ANSWER_NO_ROOM` and unread otherwise, and the place is free again. An endpoint
/// bound to a session acts at its binding's time, `now_ms` unread.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `Z_EINVAL` for
/// `ZEXT_TRANSFER_ANSWER_NONE`, `ZEXT_TRANSFER_ANSWER_NOT_HELD` (an answer to an end) or a value no
/// `ZEXT_TRANSFER_ANSWER_*` is; `ZEXT_ERR_NOT_FOUND` for
/// a place no transfer awaits the program's word in (none is offered there, the program has said,
/// or its time is over); `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_admit(
    this_: *const zext_loaned_transfer_endpoint_t,
    place: u32,
    answer: zext_transfer_answer_t,
    room: u64,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        let Some(admission) = admission_of(answer, room) else {
            return Z_EINVAL;
        };
        let Ok(place) = usize::try_from(place) else {
            return ZEXT_ERR_NOT_FOUND;
        };
        let now_ms = now_of(&state, now_ms);
        found(state.endpoint.admit(place, admission, now_ms))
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

/// The program's word, at `now_ms`, on the message received whole in `place` that a
/// `ZEXT_TRANSFER_EVENT_RECEIVED` that asks told: `ZEXT_TRANSFER_ABORT_REASON_NONE` keeps it, and
/// its sender is told it is there; any other reason rejects it, it fails
/// (`ZEXT_TRANSFER_FAILURE_REJECTED`) and its sender is told that reason. An endpoint bound to a
/// session acts at its binding's time, `now_ms` unread.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `Z_EINVAL` for a value no
/// `ZEXT_TRANSFER_ABORT_REASON_*` is, or a reason the protocol names no value for;
/// `ZEXT_ERR_NOT_FOUND` for a place no message awaits the program's word in (none is received
/// there, it is not judged, the program has said, or its time is over); `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_judge(
    this_: *const zext_loaned_transfer_endpoint_t,
    place: u32,
    reason: zext_transfer_abort_reason_t,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        let Some(verdict) = verdict_of(reason) else {
            return Z_EINVAL;
        };
        let Ok(place) = usize::try_from(place) else {
            return ZEXT_ERR_NOT_FOUND;
        };
        let now_ms = now_of(&state, now_ms);
        match state.endpoint.judge(place, verdict, now_ms) {
            Ok(()) => Z_OK,
            Err(Unjudged::NotJudging) => ZEXT_ERR_NOT_FOUND,
            Err(Unjudged::Unnamed) => Z_EINVAL,
        }
    })
}

/// What the program says of a message it judges, by its C reason; `None` for no reason there is.
fn verdict_of(reason: zext_transfer_abort_reason_t) -> Option<Verdict> {
    let reason = match reason {
        ZEXT_TRANSFER_ABORT_REASON_NONE => return Some(Verdict::Keep),
        ZEXT_TRANSFER_ABORT_REASON_BROKEN => AbortReason::Broken,
        ZEXT_TRANSFER_ABORT_REASON_LEASE => AbortReason::Lease,
        ZEXT_TRANSFER_ABORT_REASON_GONE => AbortReason::Gone,
        _ => return None,
    };
    Some(Verdict::Reject(reason))
}

/// Give back, at `now_ms`, the message received whole in `place`: its bytes are the endpoint's
/// again. An endpoint bound to a session acts at its binding's time, `now_ms` unread.
///
/// Returns `Z_ERR_NULL` for a null endpoint or the gravestone; `ZEXT_ERR_NOT_FOUND` for a place
/// that holds no message received whole, or one the program has still to judge; `Z_OK`
/// otherwise.
///
/// # Safety
/// `this_` is null or a loaned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_give_back(
    this_: *const zext_loaned_transfer_endpoint_t,
    place: u32,
    now_ms: u64,
) -> ZResult {
    guarded(|| {
        let Some(mut state) = state_of(this_) else {
            return Z_ERR_NULL;
        };
        let Ok(place) = usize::try_from(place) else {
            return ZEXT_ERR_NOT_FOUND;
        };
        let now_ms = now_of(&state, now_ms);
        found(state.endpoint.give_back(place, now_ms))
    })
}

/// Borrow an endpoint. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_loan(
    this_: *const zext_owned_transfer_endpoint_t,
) -> *const zext_loaned_transfer_endpoint_t {
    this_.cast::<zext_loaned_transfer_endpoint_t>()
}

/// The moved form of an endpoint, for `zext_transfer_endpoint_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_move(
    this_: *mut zext_owned_transfer_endpoint_t,
) -> *mut zext_moved_transfer_endpoint_t {
    this_.cast::<zext_moved_transfer_endpoint_t>()
}

/// Release an endpoint and leave the gravestone: the storage and every message sent are the
/// program's again once this returns, and an endpoint bound to a session is unbound first. A
/// second drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_transfer_endpoint_drop(this_: *mut zext_moved_transfer_endpoint_t) {
    crate::abi::owned_row!(drop zext_owned_transfer_endpoint_t, zext_transfer_endpoint_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_transfer_endpoint_t>::facts());
}

/// Let go of the endpoint a live handle holds, unbound from its links first.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_endpoint(handle: *mut c_void) {
    #[cfg(all(
        feature = "publication-options",
        feature = "link-peer",
        feature = "connectivity"
    ))]
    if let Some(state) = behind::<State>(&handle) {
        binding::unbind(state);
    }
    free_held::<State>(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_transfer_endpoint_t,
    Some(free_endpoint as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transfer_endpoint_null(
    this_: *mut zext_owned_transfer_endpoint_t,
) {
    crate::abi::owned_row!(
        null zext_owned_transfer_endpoint_t,
        zext_internal_transfer_endpoint_null,
    );
    if !this_.is_null() {
        (*this_).handle = core::ptr::null_mut();
    }
}

/// Whether the slot holds an endpoint.
///
/// # Safety
/// `this_` is null or an owned endpoint.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_transfer_endpoint_check(
    this_: *const zext_owned_transfer_endpoint_t,
) -> bool {
    crate::abi::owned_row!(
        check zext_owned_transfer_endpoint_t,
        zext_internal_transfer_endpoint_check,
    );
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;
    use crate::bytes::{
        z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
        z_string_move,
    };

    /// Control messages on one key and pieces on another, each piece put to its receiver.
    pub(super) const PROTOCOL: &str = concat!(
        r#"{"name":"asked","transfer":{"layouts":{"#,
        r#""control":{"record":[{"name":"op","bytes":1},{"name":"id","bytes":2},"#,
        r#"{"name":"by","bytes":2},{"name":"for","bytes":2},{"name":"about","bytes":2},"#,
        r#"{"name":"bytes","bytes":4},{"name":"word","bytes":1},{"name":"ms","bytes":2}]},"#,
        r#""chunk":{"record":[{"name":"id","bytes":2},{"name":"at","bytes":2},"#,
        r#"{"name":"end","bytes":1}]}},"#,
        r#""channels":{"control":{"layout":"control","classes":{"#,
        r#""offer":{"when":{"op":1},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""target":"about","total":"bytes","lease_ms":"ms"}},"#,
        r#""answer":{"when":{"op":2},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""result":"word","retry_ms":"ms"}},"#,
        r#""end":{"when":{"op":3},"roles":{"id":"id","sender":"by","receiver":"for","moved":"bytes"}},"#,
        r#""end_answer":{"when":{"op":4},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""result":"word","moved":"bytes"}},"#,
        r#""abort":{"when":{"op":5},"roles":{"id":"id","sender":"by","receiver":"for","#,
        r#""reason":"word"}},"#,
        r#""abort_answer":{"when":{"op":6},"roles":{"id":"id","sender":"by","receiver":"for"}}}},"#,
        r#""pieces":{"layout":"chunk","to":"node","classes":{"#,
        r#""piece":{"roles":{"id":"id","index":"at","last":"end"}}}}},"#,
        r#""pieces":{"size":"first","order":"strict"},"id":{"lsb":0,"width":4},"#,
        r#""results":{"accepted":1,"busy":2,"no_room":3,"invalid_size":5},"#,
        r#""reasons":{"broken":7,"lease":8},"#,
        r#""target":{"keys":"targets"},"total_max":1024}}"#,
        "\0"
    );

    /// The number the message every test sends is announced by.
    pub(super) const TARGET: u64 = 5;

    /// The protocol's result of a transfer whose message is longer than can ever be taken.
    const INVALID_SIZE: u64 = 5;

    /// The protocol's result of a transfer refused for want of room.
    const NO_ROOM: u64 = 3;

    /// The protocol's result of a receiver that is busy.
    const BUSY: u64 = 2;

    /// The longest message the receiving end takes.
    pub(super) const PLACE_BYTES: usize = 200;

    fn protocol() -> *const c_char {
        PROTOCOL.as_ptr().cast()
    }

    /// The node known by `number`.
    fn zid(number: u64) -> z_id_t {
        let mut id = [0; 16];
        id[..8].copy_from_slice(&number.to_le_bytes());
        id[15] = 0x5A;
        z_id_t { id }
    }

    /// A message of `len` bytes, no two of which 251 apart or less are alike.
    pub(super) fn message(len: usize) -> Vec<u8> {
        (0..len).map(|n| (n % 251) as u8).collect()
    }

    /// The text of a refusal, the slot dropped.
    pub(super) unsafe fn take_text(slot: &mut z_owned_string_t) -> String {
        if !z_internal_string_check(slot) {
            return String::new();
        }
        let text = z_string_loan(slot);
        let bytes = bytes_arg(z_string_data(text).cast::<u8>(), z_string_len(text));
        let out = String::from_utf8_lossy(bytes).into_owned();
        z_string_drop(z_string_move(slot));
        out
    }

    fn shape(messages: usize, places: usize) -> zext_transfer_endpoint_shape_t {
        zext_transfer_endpoint_shape_t {
            messages,
            receivers: messages,
            places,
            place_bytes: PLACE_BYTES,
            ..zext_transfer_endpoint_shape_t::default()
        }
    }

    fn options(me: u64) -> zext_transfer_endpoint_options_t {
        zext_transfer_endpoint_options_t {
            me,
            piece_bytes: 10,
            continues: 1,
            ..zext_transfer_endpoint_options_t::default()
        }
    }

    /// An endpoint made through the door over `storage`, or the code and the refusal it answered.
    unsafe fn made(
        storage: &mut [u8],
        shape: &zext_transfer_endpoint_shape_t,
        text: *const c_char,
        options: *const zext_transfer_endpoint_options_t,
    ) -> Result<zext_owned_transfer_endpoint_t, (ZResult, String)> {
        let mut owned = zext_owned_transfer_endpoint_t {
            handle: core::ptr::NonNull::<c_void>::dangling().as_ptr(),
        };
        let mut refusal: z_owned_string_t = core::mem::zeroed();
        let code = zext_transfer_endpoint_new_in(
            &mut owned,
            storage.as_mut_ptr(),
            storage.len(),
            shape,
            text,
            options,
            &mut refusal,
        );
        let said = take_text(&mut refusal);
        if code == Z_OK {
            assert!(said.is_empty(), "{said}");
            Ok(owned)
        } else {
            assert!(
                owned.handle.is_null(),
                "a refused endpoint is the gravestone"
            );
            Err((code, said))
        }
    }

    unsafe fn dropped(owned: &mut zext_owned_transfer_endpoint_t) {
        zext_transfer_endpoint_drop(zext_transfer_endpoint_move(owned));
        assert!(!zext_internal_transfer_endpoint_check(owned));
    }

    /// One end of a link the test carries.
    struct Peer {
        number: u64,
        this: zext_owned_transfer_endpoint_t,
        /// The storage its messages are received in.
        _storage: Vec<u8>,
        events: Vec<zext_transfer_endpoint_event_t>,
        received: Vec<Vec<u8>>,
    }

    impl Peer {
        unsafe fn new(number: u64, messages: usize, places: usize) -> Self {
            Self::with(number, messages, places, &options(number))
        }

        /// A peer made as `options` says.
        unsafe fn with(
            number: u64,
            messages: usize,
            places: usize,
            options: &zext_transfer_endpoint_options_t,
        ) -> Self {
            let shape = shape(messages, places);
            let mut storage = vec![0u8; places * PLACE_BYTES];
            let this = made(&mut storage, &shape, protocol(), options).expect("made");
            Self {
                number,
                this,
                _storage: storage,
                events: Vec::new(),
                received: Vec::new(),
            }
        }

        fn loan(&self) -> *const zext_loaned_transfer_endpoint_t {
            // SAFETY: the peer's own endpoint.
            unsafe { zext_transfer_endpoint_loan(&self.this) }
        }
    }

    /// Two endpoints on a link of the test's: the low end, known by 1, sends; the high end, known
    /// by 2, receives. Every sample one end puts is handed to the other where it is put to it.
    struct Link {
        now: u64,
        peers: [Peer; 2],
        /// The messages sent, held until they are over.
        sent: Vec<Vec<u8>>,
    }

    impl Link {
        fn new() -> Self {
            Self::of(&options(2))
        }

        /// A link whose high end is made as `receiver` says.
        fn of(receiver: &zext_transfer_endpoint_options_t) -> Self {
            // SAFETY: the endpoints are the link's, dropped with it.
            unsafe {
                Self {
                    now: 0,
                    peers: [Peer::new(1, 1, 0), Peer::with(2, 0, 1, receiver)],
                    sent: Vec::new(),
                }
            }
        }

        /// The program's word on the transfer offered at `place` of the high end, now.
        fn admit(&self, place: u32, result: zext_transfer_answer_t, room: u64) -> ZResult {
            // SAFETY: the peer's endpoint.
            unsafe {
                zext_transfer_endpoint_admit(self.peers[1].loan(), place, result, room, self.now)
            }
        }

        /// The program's word on the message received whole at `place` of the high end, now.
        fn judge(&self, place: u32, reason: zext_transfer_abort_reason_t) -> ZResult {
            // SAFETY: the peer's endpoint.
            unsafe { zext_transfer_endpoint_judge(self.peers[1].loan(), place, reason, self.now) }
        }

        /// The messages the high end was told were received whole, to judge.
        fn judged(&self) -> Vec<zext_transfer_endpoint_event_t> {
            let events = self.peers[1].events.iter();
            let asked = |event: &&zext_transfer_endpoint_event_t| {
                event.kind == ZEXT_TRANSFER_EVENT_RECEIVED && event.asks == 1
            };
            events.filter(asked).copied().collect()
        }

        /// The transfers the high end was told were offered.
        fn offered(&self) -> Vec<zext_transfer_endpoint_event_t> {
            let events = self.peers[1].events.iter();
            let offered = events.filter(|event| event.kind == ZEXT_TRANSFER_EVENT_OFFERED);
            offered.copied().collect()
        }

        /// Send `len` bytes from the low end to the high one: the door's code and the number.
        fn send(&mut self, len: usize) -> (ZResult, u32) {
            self.sent.push(message(len));
            let whole = self.sent.last().expect("held");
            let to = [zext_transfer_recipient_t {
                number: 2,
                node: zid(2),
            }];
            let mut number = u32::MAX;
            // SAFETY: the message is held until the link goes, and every pointer is a live local.
            let code = unsafe {
                zext_transfer_endpoint_send(
                    self.peers[0].loan(),
                    whole.as_ptr(),
                    whole.len(),
                    TARGET,
                    to.as_ptr(),
                    to.len(),
                    &mut number,
                    core::ptr::null_mut(),
                )
            };
            (code, number)
        }

        /// Put one sample of the end at `at`, when it has one.
        fn step(&mut self, at: usize) -> bool {
            let mut put = zext_transfer_put_t::default();
            // SAFETY: the peer's endpoint and a local of this build's size.
            let code = unsafe { zext_transfer_endpoint_next_put(self.peers[at].loan(), &mut put) };
            if code == ZEXT_ERR_NOT_FOUND {
                assert!(put.bytes.is_null() && put.len == 0);
                return false;
            }
            assert_eq!(code, Z_OK);
            // SAFETY: the sample lies in the endpoint's area until its next put is asked for.
            let bytes = unsafe { core::slice::from_raw_parts(put.bytes, put.len) }.to_vec();
            let settled = unsafe {
                zext_transfer_endpoint_settle(
                    self.peers[at].loan(),
                    ZEXT_TRANSFER_PUT_SENT,
                    self.now,
                )
            };
            assert_eq!(settled, Z_OK);
            let other = &self.peers[1 - at];
            let for_other = zid(other.number).id;
            if put.to == ZEXT_TRANSFER_TO_NODE && (!put.has_node || put.node.id != for_other) {
                return true;
            }
            let from = zid(self.peers[at].number);
            // SAFETY: the other peer's endpoint and live locals.
            let read = unsafe {
                zext_transfer_endpoint_receive(
                    other.loan(),
                    put.channel,
                    bytes.as_ptr(),
                    bytes.len(),
                    &from,
                    self.now,
                )
            };
            assert_eq!(read, Z_OK);
            true
        }

        /// Ask each end what came of its messages; what one receives is given back at once.
        fn listen(&mut self) {
            for peer in &mut self.peers {
                loop {
                    let mut event = zext_transfer_endpoint_event_t::default();
                    // SAFETY: the peer's endpoint and a local of this build's size.
                    let code =
                        unsafe { zext_transfer_endpoint_next_event(peer.loan(), &mut event) };
                    if code == ZEXT_ERR_NOT_FOUND {
                        assert_eq!(event.kind, ZEXT_TRANSFER_EVENT_NONE);
                        break;
                    }
                    assert_eq!(code, Z_OK);
                    // A message the program judges is the test's to judge.
                    if event.kind == ZEXT_TRANSFER_EVENT_RECEIVED && event.asks == 0 {
                        // SAFETY: the message lies in the peer's storage until it is given back.
                        let whole =
                            unsafe { core::slice::from_raw_parts(event.whole, event.whole_len) };
                        peer.received.push(whole.to_vec());
                        let back = unsafe {
                            zext_transfer_endpoint_give_back(peer.loan(), event.place, 0)
                        };
                        assert_eq!(back, Z_OK);
                    }
                    peer.events.push(event);
                }
            }
        }

        /// Put everything there is to put now.
        fn settle(&mut self) {
            loop {
                let puts = (0..2).filter(|at| self.step(*at)).count();
                self.listen();
                if puts == 0 {
                    break;
                }
            }
        }

        /// Let `ms` go by.
        fn run(&mut self, ms: u64) {
            let end = self.now + ms;
            self.settle();
            loop {
                let due = self.peers.iter().filter_map(|peer| {
                    let mut due = 0u64;
                    // SAFETY: the peer's endpoint and a local.
                    let code =
                        unsafe { zext_transfer_endpoint_get_next_due(peer.loan(), &mut due) };
                    (code == Z_OK).then_some(due)
                });
                let Some(due) = due.min().filter(|due| *due <= end) else {
                    break;
                };
                self.now = self.now.max(due);
                for peer in &self.peers {
                    // SAFETY: the peer's endpoint.
                    assert_eq!(
                        unsafe { zext_transfer_endpoint_poll(peer.loan(), self.now) },
                        Z_OK
                    );
                }
                self.settle();
            }
            self.now = end;
        }

        /// What the sender was told of its receiver, known by 2: the end and the result, the
        /// message over last.
        fn ended(&self, message: u32) -> (zext_transfer_end_t, Option<u64>) {
            let events = &self.peers[0].events;
            let last = events.last().expect("an event");
            assert_eq!(
                (last.kind, last.message),
                (ZEXT_TRANSFER_EVENT_OVER, message)
            );
            let ends: Vec<_> = events
                .iter()
                .filter(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED)
                .collect();
            assert_eq!(ends.len(), 1);
            let end = ends[0];
            assert_eq!((end.message, end.receiver), (message, 2));
            let result = (end.has & ZEXT_TRANSFER_HAS_RESULT != 0).then_some(end.result);
            (end.end, result)
        }
    }

    impl Drop for Link {
        fn drop(&mut self) {
            for peer in &mut self.peers {
                // SAFETY: the peer's endpoint, dropped once.
                unsafe { dropped(&mut peer.this) };
            }
        }
    }

    /// A message sent through the doors is received whole, told with what its offer said, and
    /// its receiver's release is told to the sender before the message is over. Turned red by an
    /// event that drops an offer's number or bit, or a put whose node is not the one named.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_message_sent_through_the_doors_is_received_whole_and_released() {
        let mut link = Link::new();
        let (code, number) = link.send(45);
        assert_eq!(code, Z_OK);
        link.run(10_000);
        assert_eq!(link.peers[1].received, [message(45)]);
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_RELEASED, Some(1)));
        let ended = link.peers[0]
            .events
            .iter()
            .find(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED);
        let answer = ended.map(|event| event.answer);
        assert_eq!(answer, Some(ZEXT_TRANSFER_ANSWER_ACCEPTED));
        let got: Vec<_> = link.peers[1].events.iter().collect();
        assert_eq!(got.len(), 1);
        let offer = got[0];
        assert_eq!(offer.kind, ZEXT_TRANSFER_EVENT_RECEIVED);
        let all = ZEXT_TRANSFER_HAS_SENDER | ZEXT_TRANSFER_HAS_TARGET | ZEXT_TRANSFER_HAS_TOTAL;
        assert_eq!(offer.has, all);
        assert_eq!((offer.sender, offer.target, offer.total), (1, TARGET, 45));
        assert_eq!(offer.whole_len, 45);
    }

    /// A message longer than the receiver's place can never be taken: it is refused with the
    /// protocol's `invalid_size`, the end says that cause, and nothing of it is received. Turned
    /// red by a result dropped from the end, or the cause read as another constant.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_message_longer_than_the_place_is_refused_for_its_size() {
        let mut link = Link::new();
        let (code, number) = link.send(PLACE_BYTES + 100);
        assert_eq!(code, Z_OK);
        link.run(10_000);
        assert!(link.peers[1].received.is_empty());
        assert!(link.peers[1].events.is_empty());
        assert_eq!(
            link.ended(number),
            (ZEXT_TRANSFER_END_REFUSED, Some(INVALID_SIZE))
        );
        let ended = link.peers[0]
            .events
            .iter()
            .find(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED);
        let answer = ended.map(|event| event.answer);
        assert_eq!(answer, Some(ZEXT_TRANSFER_ANSWER_INVALID_SIZE));
    }

    /// A sample the program could not put is asked for again after the next poll, and a receiver
    /// none of whose samples is put for 500 ms ends stalled. Turned red by
    /// `ZEXT_TRANSFER_PUT_LATER` read as another outcome, or the stalled end as another constant.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_receiver_none_of_whose_puts_is_taken_ends_stalled() {
        let mut link = Link::new();
        let (_, number) = link.send(45);
        let sender = link.peers[0].loan();
        let mut put = zext_transfer_put_t::default();
        let mut due = 0u64;
        // SAFETY: the link's endpoint and locals of this build's size.
        unsafe {
            assert_eq!(zext_transfer_endpoint_next_put(sender, &mut put), Z_OK);
            let later = zext_transfer_endpoint_settle(sender, ZEXT_TRANSFER_PUT_LATER, 0);
            assert_eq!(later, Z_OK);
            let none = zext_transfer_endpoint_next_put(sender, &mut put);
            assert_eq!(none, ZEXT_ERR_NOT_FOUND, "not before a poll");
            assert_eq!(zext_transfer_endpoint_get_next_due(sender, &mut due), Z_OK);
            assert_eq!(due, 500);
            assert_eq!(zext_transfer_endpoint_poll(sender, 499), Z_OK);
            assert_eq!(zext_transfer_endpoint_next_put(sender, &mut put), Z_OK);
            let later = zext_transfer_endpoint_settle(sender, ZEXT_TRANSFER_PUT_LATER, 499);
            assert_eq!(later, Z_OK);
            assert_eq!(zext_transfer_endpoint_poll(sender, 500), Z_OK);
        }
        link.now = 500;
        link.run(0);
        assert!(link.peers[1].received.is_empty());
        assert_eq!(link.ended(number).0, ZEXT_TRANSFER_END_STALLED);
    }

    /// A message its sender gives up while it moves fails for its receiver with the reason given,
    /// and is cancelled for the sender; a cancel of a message over finds none. Turned red by a
    /// failure whose reason or bit is dropped.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_message_given_up_fails_for_its_receiver_with_the_reason() {
        let mut link = Link::new();
        let (_, number) = link.send(45);
        // The offer, its answer and a first piece.
        assert!(link.step(0) && link.step(1) && link.step(0));
        let broken = 7;
        // SAFETY: the link's endpoint.
        let cancelled =
            unsafe { zext_transfer_endpoint_cancel(link.peers[0].loan(), number, broken) };
        assert_eq!(cancelled, Z_OK);
        link.run(10_000);
        assert!(link.peers[1].received.is_empty());
        assert_eq!(link.ended(number).0, ZEXT_TRANSFER_END_CANCELLED);
        let failed = link.peers[1]
            .events
            .iter()
            .find(|e| e.kind == ZEXT_TRANSFER_EVENT_FAILED);
        let failed = failed.expect("the receiver lost it");
        assert_eq!(failed.failure, ZEXT_TRANSFER_FAILURE_ABORTED);
        assert_ne!(failed.has & ZEXT_TRANSFER_HAS_REASON, 0);
        assert_eq!(failed.reason, broken);
        assert_eq!(failed.bytes, 10);
        // SAFETY: as above.
        let again = unsafe { zext_transfer_endpoint_cancel(link.peers[0].loan(), number, broken) };
        assert_eq!(again, ZEXT_ERR_NOT_FOUND);
    }

    /// Each message the endpoint cannot send is refused with its code and a sentence, and sends
    /// nothing. Turned red by a refusal mapped to another code, or one that leaves a put owed.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_message_refused_is_told_and_sends_nothing() {
        let mut link = Link::new();
        let whole = message(30);
        let one = [zext_transfer_recipient_t {
            number: 2,
            node: zid(2),
        }];
        let twice = [one[0], one[0]];
        let send = |link: &Link, bytes: *const u8, len: usize, to: &[zext_transfer_recipient_t]| {
            let mut refusal: z_owned_string_t = unsafe { core::mem::zeroed() };
            // SAFETY: the link's endpoint and live locals.
            unsafe {
                let code = zext_transfer_endpoint_send(
                    link.peers[0].loan(),
                    bytes,
                    len,
                    TARGET,
                    to.as_ptr(),
                    to.len(),
                    core::ptr::null_mut(),
                    &mut refusal,
                );
                (code, take_text(&mut refusal))
            }
        };
        let big = message(2000);
        for (bytes, len, to, code) in [
            (whole.as_ptr(), 0, &one[..], Z_EINVAL),
            (big.as_ptr(), big.len(), &one[..], Z_EINVAL),
            (whole.as_ptr(), whole.len(), &[][..], Z_EINVAL),
            (whole.as_ptr(), whole.len(), &twice[..], Z_ERR_OVERFLOW),
        ] {
            let (answered, said) = send(&link, bytes, len, to);
            assert_eq!(answered, code, "{said}");
            assert!(!said.is_empty());
        }
        let (answered, said) = send(&link, core::ptr::null(), 4, &one);
        assert_eq!((answered, said.as_str()), (Z_ERR_NULL, ""));
        // SAFETY: a null list with a length is refused before it is read.
        let code = unsafe {
            zext_transfer_endpoint_send(
                link.peers[0].loan(),
                whole.as_ptr(),
                whole.len(),
                TARGET,
                core::ptr::null(),
                1,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        assert_eq!(code, Z_ERR_NULL);
        let mut put = zext_transfer_put_t::default();
        // SAFETY: the link's endpoint and a local.
        let owed = unsafe { zext_transfer_endpoint_next_put(link.peers[0].loan(), &mut put) };
        assert_eq!(owed, ZEXT_ERR_NOT_FOUND, "nothing refused is put");
        // One message at a time fills the shape; the next is refused for want of room.
        assert_eq!(link.send(30).0, Z_OK);
        let (answered, said) = send(&link, whole.as_ptr(), whole.len(), &one);
        assert_eq!(answered, Z_ERR_OVERFLOW, "{said}");
    }

    /// A payload that is no message of its channel, and a channel the protocol does not have, are
    /// refused and move nothing; a channel is found by its name. Turned red by a door that takes a
    /// stray sample as a message.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_sample_that_is_no_message_is_refused() {
        let link = Link::new();
        let this = link.peers[1].loan();
        let stray = [0xFFu8; 3];
        // SAFETY: the link's endpoint and live locals.
        unsafe {
            let code =
                zext_transfer_endpoint_receive(this, 0, stray.as_ptr(), 3, core::ptr::null(), 0);
            assert_eq!(code, ZEXT_ERR_PAYLOAD_WIRE);
            let code =
                zext_transfer_endpoint_receive(this, 2, stray.as_ptr(), 3, core::ptr::null(), 0);
            assert_eq!(code, Z_EINVAL);
            let code =
                zext_transfer_endpoint_receive(this, 0, core::ptr::null(), 3, core::ptr::null(), 0);
            assert_eq!(code, Z_ERR_NULL);
            let mut put = zext_transfer_put_t::default();
            assert_eq!(
                zext_transfer_endpoint_next_put(this, &mut put),
                ZEXT_ERR_NOT_FOUND
            );
            let mut at = usize::MAX;
            assert_eq!(
                zext_transfer_endpoint_find_channel(this, c"pieces".as_ptr(), &mut at),
                Z_OK
            );
            assert_eq!(at, 1);
            let code = zext_transfer_endpoint_find_channel(this, c"none".as_ptr(), &mut at);
            assert_eq!((code, at), (ZEXT_ERR_NOT_FOUND, 1));
        }
    }

    /// An endpoint with nothing to do says so: no put, no event, nothing due, nothing to give
    /// back, and an outcome it does not know is refused. Turned red by a door that answers Z_OK
    /// with nothing written.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn an_idle_endpoint_has_nothing_to_tell() {
        let link = Link::new();
        let this = link.peers[1].loan();
        // SAFETY: the link's endpoint and live locals.
        unsafe {
            let mut due = 7u64;
            assert_eq!(
                zext_transfer_endpoint_get_next_due(this, &mut due),
                ZEXT_ERR_NOT_FOUND
            );
            assert_eq!(due, 7);
            assert_eq!(
                zext_transfer_endpoint_give_back(this, 0, 0),
                ZEXT_ERR_NOT_FOUND
            );
            assert_eq!(zext_transfer_endpoint_settle(this, 3, 0), Z_EINVAL);
            assert_eq!(
                zext_transfer_endpoint_settle(this, ZEXT_TRANSFER_PUT_SENT, 0),
                Z_OK
            );
            assert_eq!(
                zext_transfer_endpoint_cancel(this, 0, 0),
                ZEXT_ERR_NOT_FOUND
            );
            let code = zext_transfer_endpoint_cancel_received(this, 1, core::ptr::null(), 0, 0);
            assert_eq!(code, ZEXT_ERR_NOT_FOUND);
        }
        crate::sized::a_short_struct_is_refused_untouched(
            // SAFETY: the check's struct holds its `struct_size` bytes.
            |at| unsafe { zext_transfer_endpoint_next_put(this, at) },
            Z_EINVAL,
        );
        crate::sized::a_short_struct_is_refused_untouched(
            // SAFETY: as above.
            |at| unsafe { zext_transfer_endpoint_next_event(this, at) },
            Z_EINVAL,
        );
    }

    /// Each endpoint the door cannot make is refused with its code, the gravestone left and, for a
    /// description refused, the reason. Turned red by a refusal mapped to another code.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn an_endpoint_refused_is_the_gravestone() {
        let sends = shape(1, 1);
        let mut storage = vec![0u8; PLACE_BYTES];
        // SAFETY: live locals, each endpoint made dropped.
        unsafe {
            let refused = |storage: &mut [u8], shape, text, options| match made(
                storage, shape, text, options,
            ) {
                Ok(mut owned) => {
                    dropped(&mut owned);
                    panic!("made");
                }
                Err(answer) => answer,
            };
            let (code, said) = refused(&mut storage, &sends, c"{}".as_ptr(), core::ptr::null());
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert!(said.starts_with("transfer protocol: "), "{said}");
            // A piece's header takes 5 bytes of a sample of 1400.
            let long = zext_transfer_endpoint_options_t {
                piece_bytes: 1396,
                ..options(1)
            };
            let (code, said) = refused(&mut storage, &sends, protocol(), &long);
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert!(said.starts_with("options: piece_bytes "), "{said}");
            // Its control messages take 16.
            let small = zext_transfer_endpoint_options_t {
                put_bytes: 15,
                ..options(1)
            };
            let (code, said) = refused(&mut storage, &sends, protocol(), &small);
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert!(said.starts_with("options: put_bytes "), "{said}");
            // Its end asked for 3000 ms, past a lease of 2999.
            let asks = zext_transfer_endpoint_options_t {
                lease_ms: 2999,
                ..options(1)
            };
            let (code, said) = refused(&mut storage, &sends, protocol(), &asks);
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert!(said.starts_with("options: end_ms "), "{said}");
            let judges = zext_transfer_endpoint_options_t {
                judges: 1,
                judge_ms: 5001,
                ..options(1)
            };
            let (code, said) = refused(&mut storage, &sends, protocol(), &judges);
            assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE);
            assert!(said.starts_with("options: decide_ms or judge_ms"), "{said}");
            let (code, _) = refused(
                &mut storage[..PLACE_BYTES - 1],
                &sends,
                protocol(),
                &options(1),
            );
            assert_eq!(code, Z_EINVAL);
            let (code, _) = refused(&mut storage, &sends, core::ptr::null(), &options(1));
            assert_eq!(code, Z_ERR_NULL);
            let mut owned = zext_owned_transfer_endpoint_t {
                handle: core::ptr::NonNull::<c_void>::dangling().as_ptr(),
            };
            let code = zext_transfer_endpoint_new_in(
                &mut owned,
                core::ptr::null_mut(),
                PLACE_BYTES,
                &sends,
                protocol(),
                &options(1),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL);
            assert!(owned.handle.is_null());
            // An endpoint that receives nothing takes no storage, and none is lent.
            let code = zext_transfer_endpoint_new_in(
                &mut owned,
                core::ptr::null_mut(),
                0,
                &shape(1, 0),
                protocol(),
                &options(1),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_OK);
            dropped(&mut owned);
            let code = zext_transfer_endpoint_new_in(
                core::ptr::null_mut(),
                storage.as_mut_ptr(),
                storage.len(),
                &sends,
                protocol(),
                &options(1),
                core::ptr::null_mut(),
            );
            assert_eq!(code, Z_ERR_NULL);
        }
    }

    /// The storage an endpoint takes is its places' room, and a shape past what an object spans is
    /// refused. Turned red by a size that leaves out the places or overflows.
    #[test]
    fn the_storage_is_the_places_room() {
        let mut bytes = 0usize;
        // SAFETY: live locals.
        unsafe {
            assert_eq!(
                zext_transfer_endpoint_storage_size(&shape(1, 3), &mut bytes),
                Z_OK
            );
            assert_eq!(bytes, 3 * PLACE_BYTES);
            let past = zext_transfer_endpoint_shape_t {
                places: usize::MAX / 2,
                ..shape(0, 0)
            };
            assert_eq!(
                zext_transfer_endpoint_storage_size(&past, &mut bytes),
                Z_EINVAL
            );
            let null = zext_transfer_endpoint_storage_size(&shape(0, 1), core::ptr::null_mut());
            assert_eq!(null, Z_ERR_NULL);
        }
        crate::sized_in::the_size_rule_holds(&shape(1, 1), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { zext_transfer_endpoint_storage_size(at, &mut bytes) }
        });
    }

    /// The default is written by its own row through the one writer, no further than the
    /// program's `struct_size`, and states what the endpoint's own defaults state. Turned red by a
    /// preset that differs from the endpoint's default.
    #[test]
    fn the_options_default_to_the_endpoint_s() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &ENDPOINT_DEFAULTS,
            &zext_transfer_endpoint_options_t::default(),
            |a, b| a == b,
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_transfer_endpoint_options_default(at) },
        );
        // SAFETY: a null struct is the defaults.
        let read = unsafe { endpoint_options(core::ptr::null()) };
        assert_eq!(read, Ok(Options::default()));
        crate::sized_in::the_size_rule_holds(
            &zext_transfer_endpoint_options_t::default(),
            Z_OK,
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { endpoint_options(at) }.map_or_else(|code| code, |_| Z_OK),
        );
        let defaults = zext_transfer_endpoint_options_t::default();
        for at in 0..defaults.reserved_size.len() {
            let mut set = defaults;
            set.reserved_size[at] = 1;
            // SAFETY: a live struct of this build's size.
            let read = unsafe { endpoint_options(&set) };
            assert_eq!(read, Err(ZEXT_ERR_UNSUPPORTED), "byte {at}");
        }
        // A program built before `put_bytes`, `stall_ms`, `decide_ms` and `judge_ms`, or one that
        // leaves them 0, has the defaults; one built before `decides` and `judges` judges nothing.
        let unset = zext_transfer_endpoint_options_t {
            put_bytes: 0,
            stall_ms: 0,
            decides: 0,
            decide_ms: 0,
            judges: 0,
            judge_ms: 0,
            ..defaults
        };
        // SAFETY: a live struct of this build's size.
        let read = unsafe { endpoint_options(&unset) };
        let read = read.map(|o| {
            let judging = (o.decides, o.decide_ms, o.judges, o.judge_ms);
            (o.put_bytes, o.stall_ms, judging)
        });
        assert_eq!(read, Ok((1400, 500, (false, 500, false, 500))));
        let judges = zext_transfer_endpoint_options_t {
            decides: 2,
            judges: 3,
            ..defaults
        };
        // SAFETY: a live struct of this build's size.
        let read = unsafe { endpoint_options(&judges) }.map(|o| (o.decides, o.judges));
        assert_eq!(read, Ok((true, true)), "any value but 0");
        // A program built before `continues` keeps a quiet time, as the default does.
        // SAFETY: a live struct of this build's size.
        let read = unsafe { endpoint_options(&defaults) }.map(|o| o.continues);
        assert_eq!(read, Ok(false));
        let continues = zext_transfer_endpoint_options_t {
            continues: 4,
            ..defaults
        };
        // SAFETY: a live struct of this build's size.
        let read = unsafe { endpoint_options(&continues) }.map(|o| o.continues);
        assert_eq!(read, Ok(true), "any value but 0");
        let reserved = zext_transfer_endpoint_options_t {
            reserved: 1,
            ..defaults
        };
        // SAFETY: a live struct of this build's size.
        let read = unsafe { endpoint_options(&reserved) };
        assert_eq!(read, Err(ZEXT_ERR_UNSUPPORTED));
    }

    /// A link lost ends the transfer under way at once for both ends, and only once; a struct of a
    /// program built before `key` is written up to it. Turned red by a door that does not reach
    /// the endpoint's transfers of that node, or a failure mapped to another constant.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_lost_link_ends_the_transfer_for_both_ends() {
        let mut link = Link::new();
        let (_, number) = link.send(45);
        // The offer, its answer and a first piece.
        assert!(link.step(0) && link.step(1) && link.step(0));
        let (sender, receiver) = (link.peers[0].loan(), link.peers[1].loan());
        let base = core::mem::offset_of!(zext_transfer_endpoint_event_t, key);
        let mut short = zext_transfer_endpoint_event_t {
            struct_size: base,
            key: u64::MAX,
            ..zext_transfer_endpoint_event_t::default()
        };
        // SAFETY: the link's endpoints and live locals.
        unsafe {
            assert_eq!(zext_transfer_endpoint_node_gone(sender, &zid(2), 0), Z_OK);
            let again = zext_transfer_endpoint_node_gone(sender, &zid(2), 0);
            assert_eq!(again, ZEXT_ERR_NOT_FOUND);
            let none = zext_transfer_endpoint_node_gone(receiver, core::ptr::null(), 0);
            assert_eq!(none, Z_ERR_NULL);
            assert_eq!(zext_transfer_endpoint_node_gone(receiver, &zid(1), 0), Z_OK);
            assert_eq!(
                zext_transfer_endpoint_next_event(receiver, &mut short),
                Z_OK
            );
        }
        assert_eq!(short.kind, ZEXT_TRANSFER_EVENT_FAILED);
        assert_eq!(
            (short.failure, short.bytes),
            (ZEXT_TRANSFER_FAILURE_GONE, 10)
        );
        assert_eq!(
            short.has & ZEXT_TRANSFER_HAS_REASON,
            0,
            "its sender said nothing"
        );
        assert_eq!((short.struct_size, short.key), (base, u64::MAX));
        link.listen();
        // What the receiver last said is its answer, which took the transfer.
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_GONE, Some(1)));
    }

    /// A key is refused by a protocol whose messages have no place for one. Turned red by a keyed
    /// send that reaches the endpoint without its key.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_keyed_send_needs_a_protocol_with_keys() {
        let link = Link::new();
        let whole = message(30);
        let one = [zext_transfer_recipient_t {
            number: 2,
            node: zid(2),
        }];
        // SAFETY: the link's endpoint and live locals.
        unsafe {
            let mut refusal: z_owned_string_t = core::mem::zeroed();
            let code = zext_transfer_endpoint_send_keyed(
                link.peers[0].loan(),
                whole.as_ptr(),
                whole.len(),
                TARGET,
                4,
                one.as_ptr(),
                1,
                core::ptr::null_mut(),
                &mut refusal,
            );
            assert_eq!(code, Z_EINVAL);
            assert_eq!(
                take_text(&mut refusal),
                "a key is named and the protocol has no place for one, or the other way"
            );
        }
    }

    /// Every door answers a null endpoint and the gravestone without touching either, and a second
    /// drop does nothing. Turned red by a door that reads through a null handle.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn the_gravestone_is_refused_by_every_door() {
        let mut grave = zext_owned_transfer_endpoint_t {
            handle: core::ptr::null_mut(),
        };
        let byte = [0u8; 1];
        // SAFETY: the gravestone and a null pointer, which every door refuses before reading.
        unsafe {
            for this in [core::ptr::null(), zext_transfer_endpoint_loan(&grave)] {
                let mut at = 0usize;
                let mut due = 0u64;
                let mut put = zext_transfer_put_t::default();
                let mut event = zext_transfer_endpoint_event_t::default();
                let one = [zext_transfer_recipient_t {
                    number: 2,
                    node: zid(2),
                }];
                let codes = [
                    zext_transfer_endpoint_find_channel(this, c"control".as_ptr(), &mut at),
                    zext_transfer_endpoint_receive(this, 0, byte.as_ptr(), 1, core::ptr::null(), 0),
                    zext_transfer_endpoint_send(
                        this,
                        byte.as_ptr(),
                        1,
                        0,
                        one.as_ptr(),
                        1,
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                    ),
                    zext_transfer_endpoint_send_keyed(
                        this,
                        byte.as_ptr(),
                        1,
                        0,
                        0,
                        one.as_ptr(),
                        1,
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                    ),
                    zext_transfer_endpoint_cancel(this, 0, 0),
                    zext_transfer_endpoint_cancel_received(this, 0, core::ptr::null(), 0, 0),
                    zext_transfer_endpoint_node_gone(this, &zid(2), 0),
                    zext_transfer_endpoint_poll(this, 0),
                    zext_transfer_endpoint_get_next_due(this, &mut due),
                    zext_transfer_endpoint_next_put(this, &mut put),
                    zext_transfer_endpoint_settle(this, ZEXT_TRANSFER_PUT_SENT, 0),
                    zext_transfer_endpoint_next_event(this, &mut event),
                    zext_transfer_endpoint_admit(this, 0, ZEXT_TRANSFER_ANSWER_ACCEPTED, 0, 0),
                    zext_transfer_endpoint_judge(this, 0, ZEXT_TRANSFER_ABORT_REASON_NONE, 0),
                    zext_transfer_endpoint_give_back(this, 0, 0),
                ];
                assert!(codes.iter().all(|code| *code == Z_ERR_NULL), "{codes:?}");
            }
            assert!(!zext_internal_transfer_endpoint_check(&grave));
            assert!(!zext_internal_transfer_endpoint_check(core::ptr::null()));
            zext_transfer_endpoint_drop(zext_transfer_endpoint_move(&mut grave));
            zext_transfer_endpoint_drop(core::ptr::null_mut());
            zext_internal_transfer_endpoint_null(core::ptr::null_mut());
        }
    }

    /// A receiver whose options set `judges` lends each message whole to the program and tells its
    /// sender nothing until the program says: kept, the sender hears it is there; rejected, the
    /// receiver fails it and the sender hears the reason; a word on no message, of no reason or of
    /// one the protocol names no value for, is turned away. Turned red by the receive door telling
    /// the sender before the program says, or `verdict_of` reading a reason as another.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_receiver_whose_program_judges_what_it_receives_does_as_it_says() {
        let judges = zext_transfer_endpoint_options_t {
            judges: 1,
            ..options(2)
        };
        let mut link = Link::of(&judges);
        let (code, number) = link.send(30);
        assert_eq!(code, Z_OK);
        link.settle();
        let judged = link.judged();
        assert_eq!(judged.len(), 1);
        let asked = judged[0];
        // SAFETY: the message lies in the peer's storage until it is given back.
        let whole = unsafe { core::slice::from_raw_parts(asked.whole, asked.whole_len) };
        assert_eq!((asked.place, whole), (0, &message(30)[..]));
        assert!(
            link.peers[0].events.is_empty(),
            "the sender is told nothing yet"
        );
        // SAFETY: the peer's endpoint.
        let back = unsafe { zext_transfer_endpoint_give_back(link.peers[1].loan(), 0, 0) };
        assert_eq!(back, ZEXT_ERR_NOT_FOUND, "not before it is judged");
        assert_eq!(link.judge(0, 9), Z_EINVAL);
        assert_eq!(link.judge(0, ZEXT_TRANSFER_ABORT_REASON_GONE), Z_EINVAL);
        assert_eq!(
            link.judge(1, ZEXT_TRANSFER_ABORT_REASON_NONE),
            ZEXT_ERR_NOT_FOUND
        );
        assert_eq!(link.judge(0, ZEXT_TRANSFER_ABORT_REASON_NONE), Z_OK);
        let again = link.judge(0, ZEXT_TRANSFER_ABORT_REASON_NONE);
        assert_eq!(again, ZEXT_ERR_NOT_FOUND, "it has said");
        // SAFETY: the peer's endpoint.
        let back = unsafe { zext_transfer_endpoint_give_back(link.peers[1].loan(), 0, 0) };
        assert_eq!(back, Z_OK);
        link.run(10_000);
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_RELEASED, Some(1)));

        let mut link = Link::of(&judges);
        let (_, number) = link.send(30);
        link.settle();
        assert_eq!(link.judge(0, ZEXT_TRANSFER_ABORT_REASON_BROKEN), Z_OK);
        link.run(10_000);
        let mut events = link.peers[1].events.iter();
        let failed = events.find(|event| event.kind == ZEXT_TRANSFER_EVENT_FAILED);
        let failure = failed.map(|event| event.failure);
        assert_eq!(failure, Some(ZEXT_TRANSFER_FAILURE_REJECTED));
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_ABORTED, Some(7)));
    }

    /// A message the program never judges is given up when its time is over, and its sender told
    /// the reason `lease`. Turned red by a message held for a word that never comes.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_message_the_program_never_judges_is_given_up_for_its_lease() {
        let judges = zext_transfer_endpoint_options_t {
            judges: 1,
            judge_ms: 200,
            ..options(2)
        };
        let mut link = Link::of(&judges);
        let (_, number) = link.send(30);
        link.run(10_000);
        assert!(link.peers[1].received.is_empty());
        let mut events = link.peers[1].events.iter();
        let failed = events.find(|event| event.kind == ZEXT_TRANSFER_EVENT_FAILED);
        let failure = failed.map(|event| event.failure);
        assert_eq!(failure, Some(ZEXT_TRANSFER_FAILURE_LEASE));
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_ABORTED, Some(8)));
    }

    /// A receiver whose options set `decides` is told each transfer offered and answers nothing
    /// until the program says: a refusal is answered with the program's result and room, and a
    /// word on no transfer, or of no result, is turned away. Turned red by the receive door taking
    /// what the program was to judge, or `admission_of` reading an answer as another.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_receiver_whose_program_judges_answers_what_it_says() {
        let judges = zext_transfer_endpoint_options_t {
            decides: 1,
            ..options(2)
        };
        let mut link = Link::of(&judges);
        let (code, number) = link.send(30);
        assert_eq!(code, Z_OK);
        link.settle();
        let offered = link.offered();
        assert_eq!(offered.len(), 1);
        let offer = offered[0];
        assert_eq!((offer.asks, offer.place, offer.total), (1, 0, 30));
        assert!(offer.has & ZEXT_TRANSFER_HAS_TOTAL != 0);
        assert!(link.peers[1].received.is_empty(), "nothing before it says");
        assert_eq!(link.admit(0, ZEXT_TRANSFER_ANSWER_NONE, 0), Z_EINVAL);
        let end_answer = link.admit(0, ZEXT_TRANSFER_ANSWER_NOT_HELD, 0);
        assert_eq!(end_answer, Z_EINVAL, "an answer to an end, not to an offer");
        assert_eq!(link.admit(0, 7, 0), Z_EINVAL);
        assert_eq!(
            link.admit(1, ZEXT_TRANSFER_ANSWER_NO_ROOM, 0),
            ZEXT_ERR_NOT_FOUND
        );
        assert_eq!(link.admit(0, ZEXT_TRANSFER_ANSWER_NO_ROOM, 12), Z_OK);
        let again = link.admit(0, ZEXT_TRANSFER_ANSWER_ACCEPTED, 0);
        assert_eq!(again, ZEXT_ERR_NOT_FOUND, "it has said");
        link.run(10_000);
        assert!(link.peers[1].received.is_empty());
        assert_eq!(
            link.ended(number),
            (ZEXT_TRANSFER_END_REFUSED, Some(NO_ROOM))
        );

        let mut link = Link::of(&judges);
        let (_, number) = link.send(30);
        link.settle();
        assert_eq!(link.admit(0, ZEXT_TRANSFER_ANSWER_ACCEPTED, 0), Z_OK);
        link.run(10_000);
        assert_eq!(link.peers[1].received, [message(30)]);
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_RELEASED, Some(1)));
    }

    /// A transfer the program never judges is answered busy each time its time is over, and its
    /// sender, asked again as often as it asks, ends refused busy. Turned red by a place held for
    /// a word that never comes.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_transfer_the_program_never_judges_ends_refused_busy() {
        let judges = zext_transfer_endpoint_options_t {
            decides: 1,
            decide_ms: 200,
            ..options(2)
        };
        let mut link = Link::of(&judges);
        let (_, number) = link.send(30);
        link.run(10_000);
        assert!(link.peers[1].received.is_empty());
        assert_eq!(link.offered().len(), 4, "the offer and three more");
        assert_eq!(link.ended(number), (ZEXT_TRANSFER_END_REFUSED, Some(BUSY)));
        let ended = link.peers[0]
            .events
            .iter()
            .find(|event| event.kind == ZEXT_TRANSFER_EVENT_RECEIVER_ENDED);
        let answer = ended.map(|event| event.answer);
        assert_eq!(answer, Some(ZEXT_TRANSFER_ANSWER_BUSY));
    }
}

/// The host C compiler reading the extension header: the compiler, run as a process of its own,
/// is the subject, so these are apart from the unit tests above, which run in the endpoint alone.
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod header_tests {
    /// zext.h whole, after zenoh-pico.h, as a C program of a build with every transfer door
    /// includes it, compiles with every warning an error. No Rust test reads the headers, so a
    /// header that declares a name another one already declares passes every other test of this
    /// crate. The config.h is the one `wz_config.py --pico-config-h` renders for that build, the
    /// one its programs compile against; a missing interpreter or compiler fails the test.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test starts python3 and a C compiler, which the interpreter does not"
    )]
    fn the_whole_extension_header_compiles_with_every_transfer_door() {
        use std::process::Command;

        let rendered = Command::new("python3")
            .arg(wz_codegen_build::data("scripts/lib/wz_config.py"))
            .args([
                "--pico-config-h",
                "transfer-endpoint,transfer-receiver,transfer-sender",
            ])
            .output()
            .unwrap_or_else(|e| panic!("python3 could not be started: {e}"));
        assert!(
            rendered.status.success(),
            "wz_config.py --pico-config-h refused the build:\n{}",
            String::from_utf8_lossy(&rendered.stderr)
        );
        let scratch = wz_codegen_build::ScratchDir::new("wz-zext-whole-header");
        let overlay = scratch.path().join("overlay");
        std::fs::create_dir_all(overlay.join("zenoh-pico")).expect("the overlay directory");
        std::fs::write(overlay.join("zenoh-pico/config.h"), &rendered.stdout)
            .expect("the build's config.h");
        let program = scratch.path().join("whole_header.c");
        std::fs::write(
            &program,
            "#include \"zenoh-pico.h\"\n#include \"zext.h\"\nint main(void) { return 0; }\n",
        )
        .expect("the program");
        let platform = if cfg!(target_os = "macos") {
            "-DZENOH_MACOS"
        } else {
            "-DZENOH_LINUX"
        };
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let compiled = Command::new(&cc)
            .args([
                "-std=gnu11",
                "-Wall",
                "-Werror",
                "-fsyntax-only",
                platform,
                "-I",
            ])
            .arg(&overlay)
            .arg("-I")
            .arg(wz_codegen_build::data_dir("vendor/zenoh-pico/include"))
            .arg("-I")
            .arg(wz_codegen_build::data_dir("crates/wz-capi-core/include"))
            .arg(&program)
            .output()
            .unwrap_or_else(|e| panic!("the host C compiler `{cc}` could not be started: {e}"));
        assert!(
            compiled.status.success(),
            "zext.h does not compile whole:\n{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
    }
}
