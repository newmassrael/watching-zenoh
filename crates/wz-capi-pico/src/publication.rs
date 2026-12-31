// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors of a write and of a publisher's declaration that state what wz adds to their
//! upstream twins: `zext_put`, `zext_delete`, `zext_publisher_put`, `zext_publisher_delete` and
//! `zext_declare_publisher` (rule N1 of `docs/design/zext-conventions.md`).
//!
//! Each door is its upstream twin with one sized options struct more, the verb's own, read as
//! `crate::sized_in` reads one, whose every member's zero is its absent value, so NULL or a
//! zeroed struct is the twin's call. A write states a QoS laid over the write's for this write
//! only (the bundle `zext_qos_t`), the set of links a put or a delete is sent on (`zext_link_set_t`), a
//! bounded retry for links with no room (`zext_retry_t`), the one node it goes to, an
//! attachment (a delete's included) and a report of what became of it. A door is in a build
//! with any capability one of its members needs: `publication-options` for the QoS, the node,
//! the attachment and the report, `publish-retry` for the retry and `switch-doors` for the set.
//! A member whose capability the build lacks, set, is refused with `ZEXT_ERR_UNSUPPORTED`, and
//! so is a reserved byte set. The bodies the twins share take the statements as
//! `WriteStatements`, of which an upstream door hands none (`None`): its write reads no
//! statements.
//!
//! A destination is admitted on a session's write by that session's `targeted-publication`
//! policy (`ZEXT_ERR_POLICY_OFF` while it is off). A publisher's write states none: a publisher's
//! reach is what its write filter counts and its matching listeners report, fixed when it is
//! declared, and its write is refused one with `ZEXT_ERR_UNSUPPORTED`. The node a publisher is
//! for is stated as it is declared (`zext_publisher_options_t`) and admitted by the same policy;
//! it is the publisher's for its life, as its locality and its set of links are.

use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::{PublishOptions, WriteAsks};

use crate::result::ZResult;

#[cfg(feature = "publication-options")]
use core::cell::Cell;

#[cfg(feature = "publication-options")]
use wz_capi_port::FanoutError;
#[cfg(feature = "publication-fallback")]
use wz_session_core::peer_target::NodeFallback;
#[cfg(feature = "publication-options")]
use wz_session_core::peer_target::PeerTargetError;
#[cfg(feature = "publication-targets")]
use wz_session_core::peer_target::{TargetNodes, TargetNodesError};
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
use wz_session_core::qos::StatedLevels;
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
use wz_session_core::session_zid::SessionZid;

#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
use crate::abi::z_moved_bytes_t;
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
use crate::door_links::DoorRetry;
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
use crate::link_slots::zext_link_set_t;
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
use crate::pubsub::{WriteOf, WriteSource};
#[cfg(feature = "publication-options")]
use crate::result::ZEXT_ERR_POLICY_OFF;
#[cfg(any(
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ),
    feature = "publisher-settings"
))]
use crate::result::ZEXT_ERR_UNSUPPORTED;
#[cfg(feature = "publication-options")]
use crate::result::Z_EINVAL;
#[cfg(feature = "publication-options")]
use crate::result::Z_ERR_NULL;
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
use crate::result::Z_OK;
#[cfg(feature = "publication-options")]
use crate::sized::Out;
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
use crate::sized_in::SizedIn;
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
use crate::zid::z_id_t;

/// What became of a write, as its report states it.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub type zext_send_outcome_t = u8;
/// Handed to the links it may reach (and to the session's own subscribers).
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub const ZEXT_SEND_SENT: zext_send_outcome_t = 0;
/// Its publisher's write filter held it back, nothing matching it; the door answers `Z_OK`.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub const ZEXT_SEND_HELD_BACK: zext_send_outcome_t = 1;
/// Addressed to a node no established link reached when the write was made, or made with no link up
/// and no subscriber of the session's own to take it: nothing was sent, and the door answers
/// `Z_OK`.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub const ZEXT_SEND_NO_ROUTE: zext_send_outcome_t = 2;
/// Dropped for congestion: no link that was there had room for it. The door answers `Z_OK` where one
/// of them was a link to a single node and the session is a peer the library drives and whose
/// `peer-drop-told` policy is off, whose own subscribers are handed it, and the failed send's code
/// otherwise, as where groups alone were there. A write that may not be dropped, whose wait for room
/// is spent under `tx-expiry-keeps-session` off, answers `Z_OK` in every mode: its link is closed for
/// it, and the report says so.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub const ZEXT_SEND_DROPPED: zext_send_outcome_t = 3;
/// Refused, as the code the door answers says; nothing was sent.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub const ZEXT_SEND_REFUSED: zext_send_outcome_t = 4;
/// Some of the links it was made for took it and another did not: of a write to the nodes of a list
/// that are reached (`ZEXT_TARGETS_REACHED`), and of any write that may not be dropped, whose
/// other link stands. The code the door answers is the failure's where there was one.
#[cfg(any(
    feature = "publication-options",
    feature = "publication-reached-targets"
))]
pub const ZEXT_SEND_PARTIAL: zext_send_outcome_t = 5;

/// The bits of [`zext_qos_t::stated`] and of a publisher's settings' `stated` (`ZEXT_QOS_*`).
#[cfg(any(
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ),
    feature = "publisher-settings"
))]
pub type zext_qos_stated_t = u32;
/// The congestion control member is stated.
#[cfg(any(
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ),
    feature = "publisher-settings"
))]
pub const ZEXT_QOS_CONGESTION_CONTROL: zext_qos_stated_t = 1 << 0;
/// The priority member is stated.
#[cfg(any(
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ),
    feature = "publisher-settings"
))]
pub const ZEXT_QOS_PRIORITY: zext_qos_stated_t = 1 << 1;
/// The express member is stated.
#[cfg(any(
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ),
    feature = "publisher-settings"
))]
pub const ZEXT_QOS_EXPRESS: zext_qos_stated_t = 1 << 2;
/// The reliability member is stated.
#[cfg(any(
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ),
    feature = "publisher-settings"
))]
pub const ZEXT_QOS_RELIABILITY: zext_qos_stated_t = 1 << 3;
/// Every bit of [`zext_qos_t::stated`] this library has a member for.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
pub(crate) const QOS_KNOWN: zext_qos_stated_t =
    ZEXT_QOS_CONGESTION_CONTROL | ZEXT_QOS_PRIORITY | ZEXT_QOS_EXPRESS | ZEXT_QOS_RELIABILITY;

/// How a write to one node no established link reaches is sent (`ZEXT_WRITE_FALLBACK_*`).
#[cfg(feature = "publication-fallback")]
pub type zext_write_fallback_t = u8;
/// `fallback` of a write's options: a write to a node no established link reaches is sent to
/// nobody, as zenoh-pico's is.
#[cfg(feature = "publication-fallback")]
pub const ZEXT_WRITE_FALLBACK_NONE: zext_write_fallback_t = 0;
/// `fallback` of a write's options: a write to a node no established link reaches is sent to the
/// one group, of those the session joined, whose members include the node, the lowest the session
/// placed; a link up to the node takes it instead, and no group does.
#[cfg(feature = "publication-fallback")]
pub const ZEXT_WRITE_FALLBACK_GROUP: zext_write_fallback_t = 1;

/// Who chose the one node a put goes to (`ZEXT_DESTINATION_BY_*`).
#[cfg(feature = "publication-fallback")]
pub type zext_destination_by_t = u8;
/// `destination_by` of a put's options: the program chose the node `destination` names, which the
/// session's `targeted-publication` lets it do.
#[cfg(feature = "publication-fallback")]
pub const ZEXT_DESTINATION_BY_PROGRAM: zext_destination_by_t = 0;
/// `destination_by` of a put's options: the library chose the node itself, as a transfer endpoint
/// does with the one node whose link had no room for what it put to the key.
#[cfg(feature = "publication-fallback")]
pub const ZEXT_DESTINATION_BY_LIBRARY: zext_destination_by_t = 1;

/// How a write goes to the nodes `targets` names (`ZEXT_TARGETS_*`).
#[cfg(feature = "publication-reached-targets")]
pub type zext_targets_mode_t = u8;
/// `targets_mode` of a write's options: the write goes to every node `targets` names or to none.
#[cfg(feature = "publication-reached-targets")]
pub const ZEXT_TARGETS_ALL_OR_NONE: zext_targets_mode_t = 0;
/// `targets_mode` of a write's options: the write goes to each node of `targets` an established
/// link reaches, whatever becomes of the others, and passes over a node none reaches.
#[cfg(feature = "publication-reached-targets")]
pub const ZEXT_TARGETS_REACHED: zext_targets_mode_t = 1;

/// What became of one write, written into a struct the program sized (`crate::sized`) before the
/// door returns. `reserved` is written zero; it keeps the struct free of padding on every target,
/// so a member a later library adds lies past the bytes of this one.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_send_report_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// What became of the write (`ZEXT_SEND_*`).
    pub outcome: zext_send_outcome_t,
    /// Zero.
    pub reserved: [u8; 7],
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
#[cfg(feature = "publication-options")]
crate::sized::sized_out!(unsafe zext_send_report_t);

/// The QoS one write states, a bundle of the options of every write door (rule N1): no
/// `struct_size` of its own, it grows only by a member of the structs that hold it. The members
/// `stated` names are bytes holding the values of zenoh-pico's enums, as wide on every target,
/// and `is_express` is read as a byte, since a byte of a program's `bool` that is neither 0 nor 1
/// is no Rust `bool`. All zero states nothing.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_qos_t {
    /// The `ZEXT_QOS_*` bits of the members below the write states.
    pub stated: zext_qos_stated_t,
    /// A `z_congestion_control_t` value.
    pub congestion_control: u8,
    /// A `z_priority_t` value.
    pub priority: u8,
    /// A `z_reliability_t` value.
    pub reliability: u8,
    /// Whether the write is express; not zero is true.
    pub is_express: u8,
}

/// A bounded retry of a write no link has room for, a bundle of the options of every write door
/// (rule N1): the frame is offered to the links without waiting for room, and when some had none
/// the write waits `delay_us` and offers it again to those, up to `attempts` further passes. No
/// attempts state none, whatever the delay.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors",
    feature = "publisher-settings"
))]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_retry_t {
    /// The further passes after the first; zero for no retry.
    pub attempts: u32,
    /// The wait before each further pass in microseconds; zero gives the processor up once and
    /// sleeps not at all.
    pub delay_us: u32,
}

/// What a put states beside its upstream options (`zext_put`), read from a struct the program
/// sized (`crate::sized_in`). Every member's zero is its absent value. The reserved members keep
/// the struct free of padding on every target and are zero.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[repr(C)]
pub struct zext_put_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero; `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The QoS laid over the put's for this put alone.
    pub qos: zext_qos_t,
    /// The links the put is sent on; no slot for every link.
    pub links: zext_link_set_t,
    /// The retry for links with no room; all zero for none.
    pub retry: zext_retry_t,
    /// The one node the put goes to, BORROWED for the call; null for every node.
    pub destination: *const z_id_t,
    /// An attachment the put carries, MOVED in and spent whenever the struct is read.
    pub attachment: *mut z_moved_bytes_t,
    /// Where what became of the put is written before the door returns; null for no report.
    pub report: *mut zext_send_report_t,
    /// Zero; the members a program built before `targets` has end on an 8-byte boundary on every
    /// target.
    pub reserved_tail: [u8; 8 - core::mem::size_of::<usize>()],
    /// The nodes the put goes to, all of them or none, BORROWED for the call: `target_count` ids,
    /// none repeated and none all zero; null for no set. Past the base: a build without
    /// `publication-targets` refuses a set by the sized-struct rule.
    #[cfg(feature = "publication-targets")]
    pub targets: *const z_id_t,
    /// How many ids `targets` holds; zero with a null `targets`.
    #[cfg(feature = "publication-targets")]
    pub target_count: usize,
    /// How a write to the one node `destination` names is sent where no established link reaches
    /// that node: `ZEXT_WRITE_FALLBACK_NONE`, to nobody, or `ZEXT_WRITE_FALLBACK_GROUP`, to the
    /// one group whose members include it. Past the set: a build without `publication-fallback`
    /// refuses one by the sized-struct rule.
    #[cfg(feature = "publication-fallback")]
    pub fallback: zext_write_fallback_t,
    /// Who chose the one node `destination` names: `ZEXT_DESTINATION_BY_PROGRAM`, or
    /// `ZEXT_DESTINATION_BY_LIBRARY`, whose choice `targeted-publication` is not asked of.
    #[cfg(feature = "publication-fallback")]
    pub destination_by: zext_destination_by_t,
    /// Zero.
    #[cfg(feature = "publication-fallback")]
    pub reserved_fallback: [u8; 6],
    /// Where what became of each send of the write is written, link by link; null for no report.
    #[cfg(feature = "publication-fallback")]
    pub link_report: *mut crate::link_report::zext_link_report_t,
    /// Zero: with it `link_report` takes 8 bytes on every target; no byte on a 64-bit one.
    #[cfg(feature = "publication-fallback")]
    pub reserved_link_report: [u8; 8 - core::mem::size_of::<usize>()],
    /// How the write goes to the nodes `targets` names: `ZEXT_TARGETS_ALL_OR_NONE`, to every one or
    /// to none, or `ZEXT_TARGETS_REACHED`, to each an established link reaches. Past the report: a
    /// build without `publication-reached-targets` refuses one by the sized-struct rule.
    #[cfg(feature = "publication-reached-targets")]
    pub targets_mode: zext_targets_mode_t,
    /// Zero.
    #[cfg(feature = "publication-reached-targets")]
    pub reserved_targets_mode: [u8; 7],
}

/// What a delete states beside its upstream options (`zext_delete`), as [`zext_put_options_t`]
/// states it of a put: a publisher's write's ([`zext_publisher_put_options_t`]) and, past them, the set
/// of links, which a build without `publication-reached-targets` refuses by the sized-struct rule.
#[cfg(feature = "publication-reached-targets")]
#[repr(C)]
pub struct zext_delete_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The QoS laid over the delete's for this delete alone.
    pub qos: zext_qos_t,
    /// The retry for links with no room; all zero for none.
    pub retry: zext_retry_t,
    /// The one node the delete goes to, BORROWED for the call; null for every node.
    pub destination: *const z_id_t,
    /// An attachment the delete carries, which the wire's Del carries and zenoh-pico's options
    /// have no member for, MOVED in and spent whenever the struct is read.
    pub attachment: *mut z_moved_bytes_t,
    /// Where what became of the delete is written before the door returns; null for no report.
    pub report: *mut zext_send_report_t,
    /// The nodes the delete goes to, all of them or none, BORROWED for the call: `target_count`
    /// ids, none repeated and none all zero; null for no set.
    pub targets: *const z_id_t,
    /// How many ids `targets` holds; zero with a null `targets`.
    pub target_count: usize,
    /// How a write to the one node `destination` names is sent where no established link reaches
    /// that node: `ZEXT_WRITE_FALLBACK_NONE`, to nobody, or `ZEXT_WRITE_FALLBACK_GROUP`, to the
    /// one group whose members include it.
    pub fallback: zext_write_fallback_t,
    /// Zero.
    pub reserved_fallback: [u8; 7],
    /// Where what became of each send of the write is written, link by link; null for no report.
    pub link_report: *mut crate::link_report::zext_link_report_t,
    /// Zero: with it `link_report` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_link_report: [u8; 8 - core::mem::size_of::<usize>()],
    /// How the write goes to the nodes `targets` names: `ZEXT_TARGETS_ALL_OR_NONE`, to every one or
    /// to none, or `ZEXT_TARGETS_REACHED`, to each an established link reaches.
    pub targets_mode: zext_targets_mode_t,
    /// Zero.
    pub reserved_targets_mode: [u8; 7],
    /// The links the delete is sent on; no slot for every link.
    pub links: zext_link_set_t,
}

/// A delete's options in a build that reads none of the members past a publisher's write's.
#[cfg(all(
    any(feature = "publication-options", feature = "publish-retry"),
    not(feature = "publication-reached-targets")
))]
pub type zext_delete_options_t = zext_publisher_put_options_t;

/// What a publisher's put states beside its upstream options (`zext_publisher_put`), as
/// [`zext_put_options_t`] states it of a put, with no set of links, which the publisher's
/// declaration states. A destination is refused (the module doc): a publisher's reach is fixed as it
/// is declared.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[repr(C)]
pub struct zext_publisher_put_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The QoS laid over the write's for this write alone.
    pub qos: zext_qos_t,
    /// The retry for links with no room; all zero for none.
    pub retry: zext_retry_t,
    /// Null: a node named here is refused.
    pub destination: *const z_id_t,
    /// An attachment the write carries, which the wire's Del carries and zenoh-pico's options of a
    /// delete have no member for, MOVED in and spent whenever the struct is read.
    pub attachment: *mut z_moved_bytes_t,
    /// Where what became of the write is written before the door returns; null for no report.
    pub report: *mut zext_send_report_t,
    /// The nodes the write goes to, all of them or none, BORROWED for the call: `target_count`
    /// ids, none repeated and none all zero; null for no set. Past the base: a build without
    /// `publication-targets` refuses a set by the sized-struct rule.
    #[cfg(feature = "publication-targets")]
    pub targets: *const z_id_t,
    /// How many ids `targets` holds; zero with a null `targets`.
    #[cfg(feature = "publication-targets")]
    pub target_count: usize,
    /// How a write to the one node `destination` names is sent where no established link reaches
    /// that node: `ZEXT_WRITE_FALLBACK_NONE`, to nobody, or `ZEXT_WRITE_FALLBACK_GROUP`, to the
    /// one group whose members include it. Past the set: a build without `publication-fallback`
    /// refuses one by the sized-struct rule.
    #[cfg(feature = "publication-fallback")]
    pub fallback: zext_write_fallback_t,
    /// Zero.
    #[cfg(feature = "publication-fallback")]
    pub reserved_fallback: [u8; 7],
    /// Where what became of each send of the write is written, link by link; null for no report.
    #[cfg(feature = "publication-fallback")]
    pub link_report: *mut crate::link_report::zext_link_report_t,
    /// Zero: with it `link_report` takes 8 bytes on every target; no byte on a 64-bit one.
    #[cfg(feature = "publication-fallback")]
    pub reserved_link_report: [u8; 8 - core::mem::size_of::<usize>()],
    /// How the write goes to the nodes `targets` names: `ZEXT_TARGETS_ALL_OR_NONE`, to every one or
    /// to none, or `ZEXT_TARGETS_REACHED`, to each an established link reaches. Past the report: a
    /// build without `publication-reached-targets` refuses one by the sized-struct rule.
    #[cfg(feature = "publication-reached-targets")]
    pub targets_mode: zext_targets_mode_t,
    /// Zero.
    #[cfg(feature = "publication-reached-targets")]
    pub reserved_targets_mode: [u8; 7],
}

/// What a publisher's delete states beside its upstream options (`zext_publisher_delete`), as
/// [`zext_publisher_put_options_t`] states it of a put, an attachment among them.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
pub type zext_publisher_delete_options_t = zext_publisher_put_options_t;

// The header declares the two apart, each with its own base, and one type is read by one.
const _: () = assert!(
    crate::struct_bases::zext_publisher_delete_options_t
        == crate::struct_bases::zext_publisher_put_options_t
);

/// The QoS members of a struct a program sized, as the bytes it holds them in: the values of
/// zenoh-pico's enums, and a byte for a `bool`.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct QosBytes {
    /// The `ZEXT_QOS_*` bits of the members stated.
    pub(crate) stated: zext_qos_stated_t,
    pub(crate) congestion_control: u8,
    pub(crate) priority: u8,
    pub(crate) reliability: u8,
    pub(crate) is_express: u8,
}

#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
impl QosBytes {
    /// The levels these state, or the code a stated one answers: `ZEXT_ERR_UNSUPPORTED` for a
    /// bit outside `known`, the bits the struct has a member for, and `Z_EINVAL` for a value the
    /// member's zenoh-pico enum does not name. Bits of `known` past [`QOS_KNOWN`] are the
    /// caller's to read.
    pub(crate) fn levels(self, known: u32) -> Result<StatedLevels, ZResult> {
        let stated = self.stated;
        if stated & !known != 0 {
            return Err(ZEXT_ERR_UNSUPPORTED);
        }
        let named = |bit: u32| stated & bit != 0;
        // Each member read by the conversion its zenoh-pico option field is read by.
        use crate::c_enum::PicoEnum;
        let mut levels = StatedLevels::NONE;
        if named(ZEXT_QOS_CONGESTION_CONTROL) {
            let congestion = crate::qos::congestion_of(PicoEnum::from(self.congestion_control))?;
            levels = levels.with_congestion(congestion);
        }
        if named(ZEXT_QOS_PRIORITY) {
            levels = levels.with_priority(crate::qos::priority_of(PicoEnum::from(self.priority))?);
        }
        if named(ZEXT_QOS_RELIABILITY) {
            let reliability = crate::qos::reliability_of(PicoEnum::from(self.reliability))?;
            levels = levels.with_reliability(reliability);
        }
        if named(ZEXT_QOS_EXPRESS) {
            levels = levels.with_express(self.is_express != 0);
        }
        Ok(levels)
    }
}

/// What the program's options state, read and checked.
#[cfg(feature = "publication-options")]
struct Stated {
    qos: StatedLevels,
    to: Reach,
}

/// The nodes a write's options send it to.
#[cfg(feature = "publication-options")]
#[derive(Clone, Copy)]
enum Reach {
    /// Every node.
    Everyone,
    /// One node alone.
    Node(StatedNode),
    /// The nodes of a set, all of them or none, or those reached.
    #[cfg(feature = "publication-targets")]
    Set(Targets),
}

/// The one node a write goes to, and what is said of a write to one node alone.
#[cfg(feature = "publication-options")]
#[derive(Clone, Copy)]
struct StatedNode {
    zid: SessionZid,
    /// Where the write goes when no established link reaches the node.
    #[cfg(feature = "publication-fallback")]
    fallback: NodeFallback,
    /// Whether the library chose the node itself (`ZEXT_DESTINATION_BY_LIBRARY`).
    #[cfg(feature = "publication-fallback")]
    by_library: bool,
}

#[cfg(feature = "publication-options")]
impl Stated {
    /// The one node the write goes to alone.
    fn node(&self) -> Option<&StatedNode> {
        match &self.to {
            Reach::Node(node) => Some(node),
            _ => None,
        }
    }

    /// The set of nodes the write goes to.
    #[cfg(feature = "publication-targets")]
    fn targets(&self) -> Option<Targets> {
        match self.to {
            Reach::Set(targets) => Some(targets),
            _ => None,
        }
    }

    /// What `members`, options this build reads whole, state: `ZEXT_ERR_UNSUPPORTED` for a QoS
    /// bit this build does not know and for a fallback, or the library's choice, with no node,
    /// `Z_EINVAL` for a value that names nothing and for a node stated beside a set of them.
    ///
    /// # Safety
    /// The destination of `members` is null or a readable id, and its set null or that many.
    unsafe fn of(members: &WriteMembers) -> Result<Self, ZResult> {
        let qos = QosBytes {
            stated: members.qos.stated,
            congestion_control: members.qos.congestion_control,
            priority: members.qos.priority,
            reliability: members.qos.reliability,
            is_express: members.qos.is_express,
        }
        .levels(QOS_KNOWN)?;
        // SAFETY: the caller's: a readable id or null.
        let destination = match unsafe { members.destination.as_ref() } {
            Some(id) => Some(node_of(id)?),
            None => None,
        };
        // Read before the set it says how to read.
        #[cfg(feature = "publication-reached-targets")]
        let reached = match members.targets_mode {
            ZEXT_TARGETS_ALL_OR_NONE => false,
            ZEXT_TARGETS_REACHED => true,
            _ => return Err(Z_EINVAL),
        };
        // SAFETY: the caller's: null or `target_count` readable ids.
        #[cfg(feature = "publication-targets")]
        let targets = unsafe {
            Targets::of(
                members.targets,
                members.target_count,
                #[cfg(feature = "publication-reached-targets")]
                reached,
            )
        }?;
        // One node and a set of them name the write's reach twice.
        #[cfg(feature = "publication-targets")]
        let everyone = match targets {
            Some(_) if destination.is_some() => return Err(Z_EINVAL),
            Some(targets) => Reach::Set(targets),
            None => Reach::Everyone,
        };
        #[cfg(not(feature = "publication-targets"))]
        let everyone = Reach::Everyone;
        // A fallback falls back from the one node a write is addressed to: one with no node
        // states nothing this build sends.
        #[cfg(feature = "publication-fallback")]
        let fallback = match members.fallback {
            ZEXT_WRITE_FALLBACK_NONE => NodeFallback::Nothing,
            ZEXT_WRITE_FALLBACK_GROUP if destination.is_some() => NodeFallback::Groups,
            ZEXT_WRITE_FALLBACK_GROUP => return Err(ZEXT_ERR_UNSUPPORTED),
            _ => return Err(Z_EINVAL),
        };
        // Whose choice the one node was says nothing of a write to none.
        #[cfg(feature = "publication-fallback")]
        let by_library = match members.destination_by {
            ZEXT_DESTINATION_BY_PROGRAM => false,
            ZEXT_DESTINATION_BY_LIBRARY if destination.is_some() => true,
            ZEXT_DESTINATION_BY_LIBRARY => return Err(ZEXT_ERR_UNSUPPORTED),
            _ => return Err(Z_EINVAL),
        };
        let to = destination.map_or(everyone, |zid| {
            Reach::Node(StatedNode {
                zid,
                #[cfg(feature = "publication-fallback")]
                fallback,
                #[cfg(feature = "publication-fallback")]
                by_library,
            })
        });
        Ok(Self { qos, to })
    }
}

/// The set of nodes a write's options name, checked as a set (`TargetNodes::new`) as the options
/// were read: where the program's ids lie, BORROWED for the call.
#[cfg(feature = "publication-targets")]
#[derive(Clone, Copy)]
struct Targets {
    at: *const [u8; crate::zid::Z_ID_SIZE],
    count: usize,
    /// Whether the write goes to the nodes reached alone.
    #[cfg(feature = "publication-reached-targets")]
    reached: bool,
}

#[cfg(feature = "publication-targets")]
impl Targets {
    /// The set the members `at` and `count` name: none for a null `at` and no count;
    /// `Z_ERR_NULL` for a count with a null `at`; `Z_EINVAL` for no id, an all-zero id, an id
    /// that repeats an earlier one, or a count past what memory can hold. A list `reached` says
    /// goes to the nodes reached alone is one whatever its count: no id, and so a null `at` with no
    /// count, is an empty list, and an id may repeat.
    ///
    /// # Safety
    /// `at` is null or `count` readable ids.
    unsafe fn of(
        at: *const z_id_t,
        count: usize,
        #[cfg(feature = "publication-reached-targets")] reached: bool,
    ) -> Result<Option<Self>, ZResult> {
        if at.is_null() {
            if count != 0 {
                return Err(Z_ERR_NULL);
            }
            #[cfg(feature = "publication-reached-targets")]
            let absent = !reached;
            #[cfg(not(feature = "publication-reached-targets"))]
            let absent = true;
            if absent {
                return Ok(None);
            }
        }
        if count > isize::MAX as usize / crate::zid::Z_ID_SIZE {
            return Err(Z_EINVAL);
        }
        let targets = Self {
            at: at.cast(),
            count,
            #[cfg(feature = "publication-reached-targets")]
            reached,
        };
        // SAFETY: the caller's.
        unsafe { targets.nodes() }.map_err(|_| Z_EINVAL)?;
        Ok(Some(targets))
    }

    /// The nodes as the engine reads them, or why they are no such list.
    ///
    /// # Safety
    /// As [`Self::ids`] requires.
    unsafe fn nodes<'s>(self) -> Result<TargetNodes<'s>, TargetNodesError> {
        // SAFETY: the caller's.
        let ids = unsafe { self.ids() };
        #[cfg(feature = "publication-reached-targets")]
        if self.reached {
            return TargetNodes::reached(ids);
        }
        TargetNodes::new(ids)
    }

    /// The ids, where the program laid them: a `z_id_t` is its sixteen bytes and nothing else.
    ///
    /// # Safety
    /// The program's ids stand for `'s`, the call's.
    unsafe fn ids<'s>(self) -> &'s [[u8; crate::zid::Z_ID_SIZE]] {
        // An empty list may lie nowhere.
        #[cfg(feature = "publication-reached-targets")]
        if self.at.is_null() {
            return &[];
        }
        // SAFETY: the caller's; not null, and within what memory holds as it was read.
        unsafe { core::slice::from_raw_parts(self.at, self.count) }
    }
}

/// The node `id` names, as the wire carries an identity, with its trailing zero bytes cut:
/// `Z_EINVAL` for an id of no non-zero byte, which names no node.
#[cfg(feature = "publication-options")]
fn node_of(id: &z_id_t) -> Result<SessionZid, ZResult> {
    let mut bytes = id.id.as_slice();
    while let [kept @ .., 0] = bytes {
        bytes = kept;
    }
    SessionZid::new(bytes).map_err(|_| Z_EINVAL)
}

/// The code a target refused by the session's policy answers: `ZEXT_ERR_POLICY_OFF` while the
/// policy is off, `Z_EINVAL` for an identity of no node's shape.
#[cfg(feature = "publication-options")]
const fn target_refusal(refused: PeerTargetError) -> ZResult {
    match refused {
        PeerTargetError::PolicyOff(_) => ZEXT_ERR_POLICY_OFF,
        PeerTargetError::Empty | PeerTargetError::TooLong(_) => Z_EINVAL,
    }
}

/// The members a write door's options hold, each struct's own laid out as the rule N1 table
/// says: a member a verb has not reads as its zero.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[derive(Clone, Copy)]
struct WriteMembers {
    qos: zext_qos_t,
    links: zext_link_set_t,
    retry: zext_retry_t,
    destination: *const z_id_t,
    attachment: *mut z_moved_bytes_t,
    report: *mut zext_send_report_t,
    #[cfg(feature = "publication-targets")]
    targets: *const z_id_t,
    #[cfg(feature = "publication-targets")]
    target_count: usize,
    #[cfg(feature = "publication-fallback")]
    fallback: u8,
    #[cfg(feature = "publication-fallback")]
    destination_by: u8,
    #[cfg(feature = "publication-fallback")]
    link_report: *mut crate::link_report::zext_link_report_t,
    #[cfg(feature = "publication-reached-targets")]
    targets_mode: u8,
}

/// Whether the reserved bytes of the members a write's options hold past its set are zero.
#[cfg(feature = "publication-fallback")]
fn fallback_reserved_zero<const F: usize, const N: usize>(
    fallback: &[u8; F],
    link_report: &[u8; N],
    #[cfg(feature = "publication-reached-targets")] targets_mode: &[u8; 7],
) -> bool {
    #[cfg(feature = "publication-reached-targets")]
    if *targets_mode != [0; 7] {
        return false;
    }
    *fallback == [0; F] && *link_report == [0; N]
}

/// The options struct of one write door.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
pub(crate) trait WriteOptions: SizedIn + Default {
    /// The form its bytes are read in.
    const FORM: WriteForm;
}

/// The form the options of a write door are read in, every door's by one body.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteForm {
    /// A put's, its set of links between its QoS and its retry.
    Put,
    /// A publisher's put's and a publisher's delete's, and a delete's in a build whose delete has no
    /// member past them.
    #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
    Publisher,
    /// A delete's, its set of links past the publisher's members.
    #[cfg(feature = "publication-reached-targets")]
    Delete,
}

// A publisher's write's options and a delete's are read in the room of a put's.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
const _: () = {
    use core::mem::{align_of, size_of};
    assert!(size_of::<zext_publisher_put_options_t>() <= size_of::<zext_put_options_t>());
    assert!(align_of::<zext_publisher_put_options_t>() <= align_of::<zext_put_options_t>());
    assert!(size_of::<zext_delete_options_t>() <= size_of::<zext_put_options_t>());
    assert!(align_of::<zext_delete_options_t>() <= align_of::<zext_put_options_t>());
};

#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
impl Default for zext_put_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            // SAFETY: all-zero bytes are the struct's absent values (`SizedIn`).
            ..unsafe { core::mem::zeroed() }
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: nothing
// stated and null pointers.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
crate::sized_in::sized_in!(unsafe zext_put_options_t, reserved: [
    reserved_size,
    reserved_tail,
    #[cfg(feature = "publication-fallback")]
    reserved_fallback,
    #[cfg(feature = "publication-fallback")]
    reserved_link_report,
    #[cfg(feature = "publication-reached-targets")]
    reserved_targets_mode,
]);

#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
impl WriteOptions for zext_put_options_t {
    const FORM: WriteForm = WriteForm::Put;
}

#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
impl zext_put_options_t {
    /// What the struct holds.
    fn members(&self) -> WriteMembers {
        WriteMembers {
            qos: self.qos,
            links: self.links,
            retry: self.retry,
            destination: self.destination,
            attachment: self.attachment,
            report: self.report,
            #[cfg(feature = "publication-targets")]
            targets: self.targets,
            #[cfg(feature = "publication-targets")]
            target_count: self.target_count,
            #[cfg(feature = "publication-fallback")]
            fallback: self.fallback,
            #[cfg(feature = "publication-fallback")]
            destination_by: self.destination_by,
            #[cfg(feature = "publication-fallback")]
            link_report: self.link_report,
            #[cfg(feature = "publication-reached-targets")]
            targets_mode: self.targets_mode,
        }
    }

    /// Whether every reserved byte is zero, as the program must leave it.
    fn reserved_zero(&self) -> bool {
        #[cfg(feature = "publication-fallback")]
        let past_targets = fallback_reserved_zero(
            &self.reserved_fallback,
            &self.reserved_link_report,
            #[cfg(feature = "publication-reached-targets")]
            &self.reserved_targets_mode,
        );
        #[cfg(not(feature = "publication-fallback"))]
        let past_targets = true;
        past_targets
            && self
                .reserved_size
                .iter()
                .chain(&self.reserved_tail)
                .all(|byte| *byte == 0)
    }
}

#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
impl Default for zext_publisher_put_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            // SAFETY: all-zero bytes are the struct's absent values (`SizedIn`).
            ..unsafe { core::mem::zeroed() }
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
crate::sized_in::sized_in!(unsafe zext_publisher_put_options_t, reserved: [
    #[cfg(feature = "publication-fallback")]
    reserved_fallback,
    #[cfg(feature = "publication-fallback")]
    reserved_link_report,
    #[cfg(feature = "publication-reached-targets")]
    reserved_targets_mode,
]);

#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
impl WriteOptions for zext_publisher_put_options_t {
    const FORM: WriteForm = WriteForm::Publisher;
}

#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
impl zext_publisher_put_options_t {
    /// What the struct holds, its set of links the zero one.
    fn members(&self) -> WriteMembers {
        WriteMembers {
            qos: self.qos,
            links: zext_link_set_t { slots: 0 },
            retry: self.retry,
            destination: self.destination,
            attachment: self.attachment,
            report: self.report,
            #[cfg(feature = "publication-targets")]
            targets: self.targets,
            #[cfg(feature = "publication-targets")]
            target_count: self.target_count,
            #[cfg(feature = "publication-fallback")]
            fallback: self.fallback,
            // No library's own write is a delete or a publisher's.
            #[cfg(feature = "publication-fallback")]
            destination_by: ZEXT_DESTINATION_BY_PROGRAM,
            #[cfg(feature = "publication-fallback")]
            link_report: self.link_report,
            #[cfg(feature = "publication-reached-targets")]
            targets_mode: self.targets_mode,
        }
    }

    /// Whether every reserved byte is zero, as the program must leave it.
    fn reserved_zero(&self) -> bool {
        #[cfg(feature = "publication-fallback")]
        {
            fallback_reserved_zero(
                &self.reserved_fallback,
                &self.reserved_link_report,
                #[cfg(feature = "publication-reached-targets")]
                &self.reserved_targets_mode,
            )
        }
        #[cfg(not(feature = "publication-fallback"))]
        {
            true
        }
    }
}

#[cfg(feature = "publication-reached-targets")]
impl Default for zext_delete_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            // SAFETY: all-zero bytes are the struct's absent values (`SizedIn`).
            ..unsafe { core::mem::zeroed() }
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values.
#[cfg(feature = "publication-reached-targets")]
crate::sized_in::sized_in!(unsafe zext_delete_options_t, reserved: [
    reserved_fallback,
    reserved_link_report,
    reserved_targets_mode,
]);

#[cfg(feature = "publication-reached-targets")]
impl WriteOptions for zext_delete_options_t {
    const FORM: WriteForm = WriteForm::Delete;
}

#[cfg(feature = "publication-reached-targets")]
impl zext_delete_options_t {
    /// What the struct holds.
    fn members(&self) -> WriteMembers {
        WriteMembers {
            qos: self.qos,
            links: self.links,
            retry: self.retry,
            destination: self.destination,
            attachment: self.attachment,
            report: self.report,
            targets: self.targets,
            target_count: self.target_count,
            fallback: self.fallback,
            // No library's own write is a delete.
            destination_by: ZEXT_DESTINATION_BY_PROGRAM,
            link_report: self.link_report,
            targets_mode: self.targets_mode,
        }
    }

    /// Whether every reserved byte is zero, as the program must leave it.
    fn reserved_zero(&self) -> bool {
        fallback_reserved_zero(
            &self.reserved_fallback,
            &self.reserved_link_report,
            &self.reserved_targets_mode,
        )
    }
}

/// Whether `members` sets a member whose capability this build lacks: the QoS, the node, the
/// attachment or the report without `publication-options`, the retry without `publish-retry`, the
/// set of links without `switch-doors`.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
fn lacks_capability(members: &WriteMembers) -> bool {
    let publication = members.qos.stated != 0
        || !members.destination.is_null()
        || !members.attachment.is_null()
        || !members.report.is_null();
    (cfg!(not(feature = "publication-options")) && publication)
        || (cfg!(not(feature = "publish-retry")) && members.retry != zext_retry_t::default())
        || (cfg!(not(feature = "switch-doors")) && members.links.slots != 0)
}

/// What one write states beside its upstream options, as a door read them, and where what became
/// of it is reported: what the bodies the doors share with their upstream twins take. Every
/// upstream door hands [`Self::none`]. The attachment it was handed is its own, let go with it.
pub(crate) struct WriteStatements {
    /// The set of links the program stated, which the door admits; none of options refused.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    links: zext_link_set_t,
    /// The retry the program stated, which the door admits; none of options refused.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    retry: zext_retry_t,
    /// What the program stated, or the code its reading answered.
    #[cfg(feature = "publication-options")]
    stated: Result<Stated, ZResult>,
    /// The attachment the program moved in, spent whenever its struct was read.
    #[cfg(feature = "publication-options")]
    attachment: Option<crate::bytes::ByteBuf>,
    /// The program's report.
    #[cfg(feature = "publication-options")]
    report: Option<Out<zext_send_report_t>>,
    /// What became of the write, once the body knows it.
    #[cfg(feature = "publication-options")]
    outcome: Cell<Option<zext_send_outcome_t>>,
    /// The program's report of the write's sends, link by link.
    #[cfg(feature = "publication-fallback")]
    link_report: Option<crate::link_report::ReportOut>,
    /// The code reading the options answered, in a build that keeps none of what a write
    /// states but its set of links or its retry, which the door hands apart.
    #[cfg(all(
        any(feature = "publish-retry", feature = "switch-doors"),
        not(feature = "publication-options")
    ))]
    refused: Result<(), ZResult>,
    /// The put the write is as one left to the nodes that stand for links of its publisher
    /// (`ZEXT_AFTER_ANSWER_LEFT`).
    #[cfg(feature = "replay-cache")]
    left_to_nodes: Option<wz_capi_port::LeftPut>,
}

impl WriteStatements {
    /// Nothing stated but that the write is left to the nodes (`ZEXT_AFTER_ANSWER_LEFT`) as `put`.
    #[cfg(feature = "replay-cache")]
    pub(crate) const fn left_to_nodes(put: Option<wz_capi_port::LeftPut>) -> Self {
        let mut stated = Self::none();
        stated.left_to_nodes = put;
        stated
    }

    /// Have what becomes of the write told in `report`, unless that is null; the code of one that is
    /// too short.
    ///
    /// # Safety
    /// `report` is null or as [`Out::of`] requires.
    #[cfg(feature = "replay-cache")]
    pub(crate) unsafe fn reports_to(
        &mut self,
        report: *mut zext_send_report_t,
    ) -> Result<(), ZResult> {
        if !report.is_null() {
            // SAFETY: the caller's.
            self.report = Some(unsafe { Out::of(report) }?);
        }
        Ok(())
    }

    /// Nothing stated: a twin's NULL options.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors",
        feature = "replay-cache"
    ))]
    const fn none() -> Self {
        Self {
            #[cfg(any(
                feature = "publication-options",
                feature = "publish-retry",
                feature = "switch-doors"
            ))]
            links: zext_link_set_t { slots: 0 },
            #[cfg(any(
                feature = "publication-options",
                feature = "publish-retry",
                feature = "switch-doors"
            ))]
            retry: zext_retry_t {
                attempts: 0,
                delay_us: 0,
            },
            #[cfg(feature = "publication-options")]
            stated: Ok(Stated {
                qos: StatedLevels::NONE,
                to: Reach::Everyone,
            }),
            #[cfg(feature = "publication-options")]
            attachment: None,
            #[cfg(feature = "publication-options")]
            report: None,
            #[cfg(feature = "publication-options")]
            outcome: Cell::new(None),
            #[cfg(feature = "publication-fallback")]
            link_report: None,
            #[cfg(all(
                any(feature = "publish-retry", feature = "switch-doors"),
                not(feature = "publication-options")
            ))]
            refused: Ok(()),
            #[cfg(feature = "replay-cache")]
            left_to_nodes: None,
        }
    }

    /// The write refused with `code` once what it moved in is spent.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    fn refuse(&mut self, code: ZResult) {
        #[cfg(feature = "publication-options")]
        {
            self.stated = Err(code);
        }
        #[cfg(not(feature = "publication-options"))]
        {
            self.refused = Err(code);
        }
    }

    /// Whether the options were read whole, nothing refused, so their set of links and their
    /// retry are the door's to admit.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    fn read_whole(&self) -> bool {
        #[cfg(feature = "publication-options")]
        {
            self.stated.is_ok()
        }
        #[cfg(not(feature = "publication-options"))]
        {
            self.refused.is_ok()
        }
    }

    /// Read the program's options at `at` over these, which state nothing yet, under the
    /// sized-struct rule: nothing stated for a null `at`, the upstream twin's call. The moved
    /// attachment is spent whenever the struct is read, one longer than this build's included; a
    /// struct short of its base is not read, and its attachment stays the program's. A refusal is kept as the code the write answers once
    /// what it moved in is spent ([`Self::admitted`]): the size rule's, `ZEXT_ERR_UNSUPPORTED`
    /// for a reserved byte set or a member whose capability the build lacks
    /// ([`lacks_capability`]), then a short report's and the QoS's and the node's own.
    ///
    /// # Safety
    /// `at` is null or a struct of `struct_size` readable bytes whose attachment is null or a
    /// valid moved payload, its destination null or a readable id, and its report null or a
    /// struct of `struct_size` writable bytes.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    #[inline(always)]
    unsafe fn read_options<T: WriteOptions>(&mut self, at: *const T) {
        // SAFETY: the caller's, `T` read in the form it is laid out in.
        unsafe { self.read_form(at.cast::<u8>(), T::FORM) }
    }

    /// [`Self::read_options`] of the options at `at`, laid out as `form` says.
    ///
    /// # Safety
    /// As [`Self::read_options`] requires of the struct of `form`.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    // Out of line, and written where the door keeps it: a value answered is copied there, and the
    // copy reads in one load what was just written in several.
    #[inline(never)]
    unsafe fn read_form(&mut self, at: *const u8, form: WriteForm) {
        if at.is_null() {
            return;
        }
        let (own, base) = match form {
            WriteForm::Put => (
                core::mem::size_of::<zext_put_options_t>(),
                crate::struct_bases::zext_put_options_t,
            ),
            #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
            WriteForm::Publisher => (
                core::mem::size_of::<zext_publisher_put_options_t>(),
                crate::struct_bases::zext_publisher_put_options_t,
            ),
            #[cfg(feature = "publication-reached-targets")]
            WriteForm::Delete => (
                core::mem::size_of::<zext_delete_options_t>(),
                crate::struct_bases::zext_delete_options_t,
            ),
        };
        // SAFETY: the caller's.
        let code = unsafe { crate::sized_in::judge_size(at, own, base) };
        // A struct longer than this build's with a byte set past it is refused below: what it
        // moves in is spent as a read struct's is.
        if !matches!(code, Z_OK | ZEXT_ERR_UNSUPPORTED) {
            return self.refuse(code);
        }
        // Read where the program laid it, where every byte of this build's struct lies there; a
        // program built before a member hands a shorter one, read over zeros.
        let mut held: core::mem::MaybeUninit<zext_put_options_t>;
        // SAFETY: the caller's: `struct_size` is the first word.
        let whole = unsafe { at.cast::<usize>().read_unaligned() } >= own;
        let at = if whole && at.cast::<zext_put_options_t>().is_aligned() {
            at
        } else {
            held = core::mem::MaybeUninit::zeroed();
            let over = held.as_mut_ptr().cast::<u8>();
            // SAFETY: a struct judged at least `base` bytes long, into `own` bytes of the widest
            // form's.
            unsafe { crate::sized_in::read_judged(at, over, own, base) };
            over
        };
        let (members, reserved_zero) = match form {
            WriteForm::Put => {
                // SAFETY: `own` readable and aligned bytes of the program's, or zeros with the program's
                // over them: a put's options either way.
                let read = unsafe { &*at.cast::<zext_put_options_t>() };
                (read.members(), read.reserved_zero())
            }
            #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
            WriteForm::Publisher => {
                // SAFETY: the same of a publisher's write's, no wider and no more aligned than a put's.
                let read = unsafe { &*at.cast::<zext_publisher_put_options_t>() };
                (read.members(), read.reserved_zero())
            }
            #[cfg(feature = "publication-reached-targets")]
            WriteForm::Delete => {
                // SAFETY: the same of a delete's, no wider and no more aligned than a put's.
                let read = unsafe { &*at.cast::<zext_delete_options_t>() };
                (read.members(), read.reserved_zero())
            }
        };
        let whole = code == Z_OK && reserved_zero && !lacks_capability(&members);
        #[cfg(feature = "publication-options")]
        {
            // The attachment is sent in one piece; no room for its join refuses the write.
            let joined = if members.attachment.is_null() {
                Ok(())
            } else {
                // SAFETY: the caller's: a moved payload.
                unsafe { crate::bytes::take_moved_bytes(members.attachment) }
                    .map(|attachment| self.attachment = attachment)
                    .map_err(crate::bytes::no_room_code)
            };
            // Read whatever the rest of the struct states, as a report read is one the door writes
            // on every path.
            // SAFETY: the caller's.
            let reports = unsafe { self.take_reports(&members) };
            self.stated = if whole {
                // SAFETY: the caller's.
                joined
                    .and(reports)
                    .and_then(|()| unsafe { Stated::of(&members) })
            } else {
                Err(ZEXT_ERR_UNSUPPORTED)
            };
        }
        #[cfg(not(feature = "publication-options"))]
        {
            // A build without the capability sends no attachment: it is spent here.
            // SAFETY: the caller's: a moved payload or null.
            unsafe { crate::bytes::z_bytes_drop(members.attachment) };
            if !whole {
                self.refused = Err(ZEXT_ERR_UNSUPPORTED);
            }
        }
        if self.read_whole() {
            self.links = members.links;
            self.retry = members.retry;
        }
    }

    /// What [`Self::read_options`] reads of the options at `at`.
    ///
    /// # Safety
    /// As [`Self::read_options`]'s.
    #[cfg(all(
        test,
        any(
            feature = "publication-options",
            feature = "publish-retry",
            feature = "switch-doors"
        )
    ))]
    unsafe fn of<T: WriteOptions>(at: *const T) -> Self {
        let mut stated = Self::none();
        // SAFETY: the caller's.
        unsafe { stated.read_options(at) };
        stated
    }

    /// Take the reports `members` name, where the program laid them: the write's own, then the one of
    /// its sends link by link, or the code of the first this library cannot write, a later one then
    /// not read.
    ///
    /// # Safety
    /// Each is null or a report of its `struct_size` writable bytes, the entries of the second
    /// `capacity` writable ones.
    #[cfg(feature = "publication-options")]
    unsafe fn take_reports(&mut self, members: &WriteMembers) -> Result<(), ZResult> {
        if !members.report.is_null() {
            // SAFETY: the caller's.
            self.report = Some(unsafe { Out::of(members.report) }?);
        }
        #[cfg(feature = "publication-fallback")]
        if !members.link_report.is_null() {
            // SAFETY: the caller's.
            self.link_report =
                Some(unsafe { crate::link_report::ReportOut::of(members.link_report) }?);
        }
        // A list is answered by what each of its links made of the write, and the write's own report
        // says whether a link was there for it: its links are counted for either, whether or not the
        // program handed a report of them.
        #[cfg(feature = "publication-fallback")]
        {
            #[cfg(feature = "publication-reached-targets")]
            let to_a_list = members.targets_mode == ZEXT_TARGETS_REACHED;
            #[cfg(not(feature = "publication-reached-targets"))]
            let to_a_list = false;
            if self.link_report.is_none() && (to_a_list || self.report.is_some()) {
                self.link_report = Some(crate::link_report::ReportOut::unread());
            }
        }
        Ok(())
    }

    /// Whether the write is made as its options state it, or the code it answers, read once what
    /// it moved in is spent: the code its reading answered; `Z_EINVAL` for an attachment stated
    /// both here and in the upstream options (`attaches`); and for a destination,
    /// `ZEXT_ERR_POLICY_OFF` while `policy`, the snapshot of the session written on, has its
    /// `targeted-publication` off, and `ZEXT_ERR_UNSUPPORTED` on a publisher's write (`None`).
    pub(crate) fn admitted(
        &self,
        attaches: bool,
        policy: Option<&SessionPolicy>,
    ) -> Result<(), ZResult> {
        #[cfg(feature = "publication-options")]
        {
            let stated = self.stated.as_ref().map_err(|code| *code)?;
            if self.attachment.is_some() && attaches {
                return Err(Z_EINVAL);
            }
            if let Some(node) = stated.node() {
                let policy = policy.ok_or(ZEXT_ERR_UNSUPPORTED)?;
                // The policy says what a program may name, and none named this one.
                #[cfg(feature = "publication-fallback")]
                if node.by_library {
                    return Ok(());
                }
                wz_session_core::peer_target::admit_publication_by(
                    Some(node.zid.as_slice()),
                    policy,
                )
                .map_err(target_refusal)?;
            }
            Ok(())
        }
        #[cfg(all(
            any(feature = "publish-retry", feature = "switch-doors"),
            not(feature = "publication-options")
        ))]
        {
            let _ = (attaches, policy);
            self.refused
        }
        #[cfg(not(any(
            feature = "publication-options",
            feature = "publish-retry",
            feature = "switch-doors"
        )))]
        {
            let _ = (self, attaches, policy);
            Ok(())
        }
    }

    /// Whether the set of nodes the write states is admitted, read once [`Self::admitted`] admitted
    /// the rest: `admits` whether the session it is made on (`targeted-publication`), or its
    /// publisher, takes one. Of a refusal alone `addressed` is asked, which takes the session's
    /// lock: `Z_EINVAL` on a publisher declared for one node, whose writes go to that node alone and
    /// which only a session whose policy is on declares, else `ZEXT_ERR_POLICY_OFF`. A write that
    /// states no set is admitted, and neither is read.
    #[cfg(feature = "publication-targets")]
    #[inline(always)]
    pub(crate) fn targets_admitted(
        &self,
        admits: impl FnOnce() -> bool,
        addressed: impl FnOnce() -> bool,
    ) -> Result<(), ZResult> {
        let Ok(Stated {
            to: Reach::Set(_), ..
        }) = &self.stated
        else {
            return Ok(());
        };
        if admits() {
            Ok(())
        } else if addressed() {
            Err(Z_EINVAL)
        } else {
            Err(ZEXT_ERR_POLICY_OFF)
        }
    }

    /// Lay what the write states over `opts`, where they lie: its QoS over theirs, its attachment,
    /// its destination or its set of nodes. Once [`Self::admitted`] admitted it.
    pub(crate) fn apply<'s>(&'s self, opts: &mut PublishOptions<'s>) {
        #[cfg(feature = "replay-cache")]
        {
            opts.left_to_nodes = self.left_to_nodes;
        }
        #[cfg(feature = "publication-options")]
        {
            if let Ok(stated) = &self.stated {
                stated.qos.apply(opts);
                let node = stated.node();
                opts.target_peer = node.map(|node| node.zid);
                #[cfg(feature = "publication-fallback")]
                {
                    opts.node_fallback = node.map_or(NodeFallback::Nothing, |node| node.fallback);
                }
                #[cfg(feature = "publication-targets")]
                {
                    opts.target_nodes = stated.targets().and_then(|targets| {
                        // SAFETY: the program's ids stand for the call, which `self` is made for.
                        unsafe { targets.nodes() }.ok()
                    });
                }
            }
            if let Some(attachment) = self.attachment() {
                opts.set_attachment(attachment);
            }
            #[cfg(feature = "publication-fallback")]
            {
                opts.link_report = self
                    .link_report
                    .as_ref()
                    .map(wz_session_core::link_report::ReportRef::of);
            }
        }
        #[cfg(not(feature = "publication-options"))]
        {
            let _ = (self, opts);
        }
    }

    /// The attachment the write states, in the one piece it is sent in.
    pub(crate) fn attachment(&self) -> Option<&[u8]> {
        #[cfg(feature = "publication-options")]
        {
            let attachment = self.attachment.as_ref();
            attachment.map(|attachment| attachment.flat().unwrap_or_default())
        }
        #[cfg(not(feature = "publication-options"))]
        {
            let _ = self;
            None
        }
    }

    /// Whether the write states no more than its publisher's plan is sent with, and none of it
    /// refused: the levels it rides by ([`Self::own_levels`]), its attachment, the reports of the
    /// write and of its sends, and a list of nodes sent to those reached ([`Self::asks`]). Such a
    /// write of a publisher goes the plain way its filter keeps, and any other builds its options.
    pub(crate) fn goes_by_plan(&self) -> bool {
        #[cfg(feature = "publication-options")]
        {
            self.stated.as_ref().is_ok_and(|stated| {
                #[cfg(feature = "publication-reached-targets")]
                let set = stated.targets().is_some_and(|targets| !targets.reached);
                #[cfg(all(
                    feature = "publication-targets",
                    not(feature = "publication-reached-targets")
                ))]
                let set = stated.targets().is_some();
                #[cfg(not(feature = "publication-targets"))]
                let set = false;
                stated.node().is_none() && !set
            })
        }
        #[cfg(all(
            any(feature = "publish-retry", feature = "switch-doors"),
            not(feature = "publication-options")
        ))]
        {
            self.refused.is_ok()
        }
        #[cfg(not(any(
            feature = "publication-options",
            feature = "publish-retry",
            feature = "switch-doors"
        )))]
        {
            let _ = self;
            true
        }
    }

    /// Whether the write states nothing but the levels it rides by, its own report and that it is
    /// left to the nodes, and none of it refused: a put of a payload alone that does is asked of its publisher's plan before anything is made of it
    /// (`crate::pubsub::publisher_door`).
    #[inline(always)]
    pub(crate) fn levels_alone(&self) -> bool {
        #[cfg(any(
            feature = "publication-options",
            feature = "publish-retry",
            feature = "switch-doors"
        ))]
        let once = self.retry.attempts == 0;
        #[cfg(not(any(
            feature = "publication-options",
            feature = "publish-retry",
            feature = "switch-doors"
        )))]
        let once = true;
        #[cfg(feature = "publication-fallback")]
        let of_links = (self.link_report.as_ref()).is_some_and(|report| report.is_handed())
            || self.asks().is_some_and(|asks| asks.names_nodes().is_some());
        #[cfg(not(feature = "publication-fallback"))]
        let of_links = false;
        once && self.goes_by_plan() && self.attachment().is_none() && !of_links
    }

    /// What a write its publisher's plan sends asks of the faces it goes to ([`Self::goes_by_plan`]):
    /// the report of its sends, the nodes it names and whether it is left to those that stand for
    /// links. `None` for one that asks none of them.
    pub(crate) fn asks(&self) -> Option<WriteAsks<'_>> {
        #[cfg(feature = "replay-cache")]
        let left = self.left_to_nodes.is_some();
        #[cfg(not(feature = "replay-cache"))]
        let left = false;
        let none = WriteAsks::NONE;
        #[cfg(feature = "replay-cache")]
        let none = none.with_left_to_nodes(self.left_to_nodes);
        #[cfg(feature = "publication-fallback")]
        {
            let nodes = (self.stated.as_ref().ok())
                .and_then(Stated::targets)
                // SAFETY: the program's ids stand for the call, which `self` is made for.
                .and_then(|targets| unsafe { targets.nodes() }.ok());
            let report = self.link_report.as_ref();
            (left || nodes.is_some() || report.is_some()).then(|| {
                none.with_nodes(nodes)
                    .with_link_report(report.map(wz_session_core::link_report::ReportRef::of))
            })
        }
        #[cfg(not(feature = "publication-fallback"))]
        {
            let _ = self;
            left.then_some(none)
        }
    }

    /// The levels the write rides by where it states any, laid over those of the word `bits`, which
    /// its entity sends every write with; none for a write that states none, which rides by those.
    pub(crate) fn own_levels(&self, bits: u32) -> wz_session_core::qos::OwnLevels {
        #[cfg(feature = "publication-options")]
        if let Ok(Stated { qos, .. }) = &self.stated {
            if qos.any() {
                return wz_session_core::qos::OwnLevels::of_bits(qos.over(bits));
            }
        }
        #[cfg(not(feature = "publication-options"))]
        let _ = (self, bits);
        wz_session_core::qos::OwnLevels::NONE
    }

    /// The node the write goes to alone; `None` for every node.
    #[cfg(feature = "publication-options")]
    pub(crate) fn destination(&self) -> Option<&[u8]> {
        self.stated
            .as_ref()
            .ok()
            .and_then(Stated::node)
            .map(|node| node.zid.as_slice())
    }

    /// Whether a write to one node no established link reaches goes to the group that holds it:
    /// never in a build that sends none so.
    #[cfg(feature = "publication-options")]
    pub(crate) fn falls_back(&self) -> bool {
        #[cfg(feature = "publication-fallback")]
        {
            self.stated.as_ref().is_ok_and(|stated| {
                stated
                    .node()
                    .is_some_and(|node| node.fallback == NodeFallback::Groups)
            })
        }
        #[cfg(not(feature = "publication-fallback"))]
        {
            let _ = self;
            false
        }
    }

    /// The write was addressed to a node no established link reached, and nothing was sent.
    #[cfg(feature = "publication-options")]
    pub(crate) fn no_route(&self) {
        self.outcome.set(Some(ZEXT_SEND_NO_ROUTE));
    }

    /// The write's filter held it back.
    pub(crate) fn held_back(&self) {
        #[cfg(feature = "publication-options")]
        self.outcome.set(Some(ZEXT_SEND_HELD_BACK));
        #[cfg(not(feature = "publication-options"))]
        let _ = self;
    }

    /// What a write to a list came to, by what each of its links made of it and the subscribers of
    /// the session `sent` says it was handed to: `None` for another write, and for one the engine's
    /// answer says whole, each link having taken it or none, with a failure to say why.
    #[cfg(feature = "publication-reached-targets")]
    fn sent_to_list(
        &self,
        sent: &Result<usize, wz_capi_port::FanoutError>,
    ) -> Option<zext_send_outcome_t> {
        let listed = |stated: &Stated| stated.targets().is_some_and(|targets| targets.reached);
        self.stated.as_ref().ok().filter(|stated| listed(stated))?;
        let (made, took) = self.link_report.as_ref()?.sends();
        if took == made {
            return None;
        }
        // The session's own subscribers are handed it only once the links are done with no failure.
        match sent {
            _ if took > 0 => Some(ZEXT_SEND_PARTIAL),
            Ok(1..) => Some(ZEXT_SEND_PARTIAL),
            Ok(0) => Some(ZEXT_SEND_DROPPED),
            Err(_) => None,
        }
    }

    /// The engine answered `sent` of the write.
    pub(crate) fn sent(&self, sent: &Result<usize, wz_capi_port::FanoutError>) {
        #[cfg(feature = "publication-reached-targets")]
        if let Some(outcome) = self.sent_to_list(sent) {
            self.outcome.set(Some(outcome));
            return;
        }
        #[cfg(feature = "publication-options")]
        self.outcome.set(Some(match sent {
            // No link was there to take it, and no subscriber of the session's own did.
            #[cfg(feature = "publication-fallback")]
            Ok(0) if (self.link_report.as_ref()).is_some_and(|report| report.reached_none()) => {
                ZEXT_SEND_NO_ROUTE
            }
            // Its links had no room for it, and a peer's put goes on: the code tells no drop of it.
            #[cfg(feature = "publication-fallback")]
            Ok(_) if (self.link_report.as_ref()).is_some_and(|report| report.found_no_room()) => {
                ZEXT_SEND_DROPPED
            }
            Ok(_) => ZEXT_SEND_SENT,
            Err(FanoutError::HeldConduit) => ZEXT_SEND_DROPPED,
            Err(FanoutError::TookInPart | FanoutError::LostInPart) => ZEXT_SEND_PARTIAL,
            // Its retry ended with no link having had room for it.
            #[cfg(feature = "publish-retry")]
            Err(FanoutError::RetrySpent) => ZEXT_SEND_DROPPED,
            // A node of the write's set that nothing reached, or a list of which none was: sent to
            // none.
            #[cfg(feature = "publication-targets")]
            Err(FanoutError::NotHonoured(wz_capi_port::StatementNotHonoured::NodesUnreached)) => {
                ZEXT_SEND_NO_ROUTE
            }
            Err(_) => ZEXT_SEND_REFUSED,
        }));
        #[cfg(not(feature = "publication-options"))]
        let _ = (self, sent);
    }

    /// Write the report, where the program gave one, and hand back `code`, what the door answers:
    /// what the body found of the write, or for a write it answered before the engine took it,
    /// sent where `code` is `Z_OK` and refused where it is not.
    #[cfg(any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    ))]
    pub(crate) fn finish(&self, code: ZResult) -> ZResult {
        #[cfg(feature = "publication-options")]
        if let Some(report) = &self.report {
            let outcome = self.outcome.get().unwrap_or(if code == Z_OK {
                ZEXT_SEND_SENT
            } else {
                ZEXT_SEND_REFUSED
            });
            report.put(&zext_send_report_t {
                struct_size: 0,
                outcome,
                reserved: [0; 7],
            });
        }
        code
    }
}

/// The set of links `links` states, admitted on the session `zs` names
/// (`crate::link_sets::links_on`); none in a build without `switch-doors`, whose doors refused a
/// set before it is handed here.
///
/// # Safety
/// `zs` is null or a live loaned session.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
unsafe fn links_on(
    zs: *const crate::session::z_loaned_session_t,
    links: zext_link_set_t,
) -> crate::door_links::DoorLinks {
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's.
        unsafe { crate::link_sets::links_on(zs, links) }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        let _ = (zs, links);
        crate::door_links::DoorLinks::NONE
    }
}

/// The retry `retry` states, admitted on the session `zs` names
/// (`crate::publish_retry::admitted_on`); none in a build without `publish-retry`, whose doors
/// refused a retry before it is handed here.
///
/// # Safety
/// `zs` is null or a live loaned session.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
unsafe fn retry_on(
    zs: *const crate::session::z_loaned_session_t,
    retry: zext_retry_t,
) -> DoorRetry {
    #[cfg(feature = "publish-retry")]
    {
        // SAFETY: the caller's.
        unsafe { crate::publish_retry::admitted_on(zs, retry) }
    }
    #[cfg(not(feature = "publish-retry"))]
    {
        let _ = (zs, retry);
        DoorRetry::NONE
    }
}

/// The retry `retry` states, shaped and not yet admitted: a publisher's write admits it by the
/// policy its publisher kept from its session.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
fn retry_shaped(retry: zext_retry_t) -> DoorRetry {
    #[cfg(feature = "publish-retry")]
    {
        DoorRetry::of(Ok(crate::publish_retry::retry_of(retry)))
    }
    #[cfg(not(feature = "publish-retry"))]
    {
        let _ = retry;
        DoorRetry::NONE
    }
}

/// The write of a session's door of this module, `stated` what the door read of its options: its
/// upstream twin's body (`crate::pubsub::write_family`) on the set of links and with the retry the
/// options state, each admitted on the session `zs` names, then the report. A refusal is answered
/// once the payload and the upstream options' moved values are spent, as that body spends them on
/// every path.
///
/// # Safety
/// As `crate::pubsub::write_family`'s; what `stated` points at stands as
/// `WriteStatements::read_options` requires.
// Out of line, and handed what was read where it lies: a door is its arguments and two calls.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[inline(never)]
unsafe fn write_stated(
    (zs, keyexpr): (
        *const crate::session::z_loaned_session_t,
        *const crate::abi::z_loaned_keyexpr_t,
    ),
    payload: *mut z_moved_bytes_t,
    write: WriteOf,
    stated: WriteStatements,
) -> ZResult {
    // SAFETY: the caller's.
    let (links, retry) = unsafe { (links_on(zs, stated.links), retry_on(zs, stated.retry)) };
    let source = WriteSource::Session { zs, keyexpr, links };
    // SAFETY: the caller's.
    let code = unsafe { crate::pubsub::write_family(source, payload, write, retry, Some(&stated)) };
    stated.finish(code)
}

/// [`write_stated`] for a publisher's door (`crate::pubsub::publisher_door`), whose retry is
/// admitted by the policy the publisher kept.
///
/// # Safety
/// As `crate::pubsub::publisher_door`'s; `ext` as [`WriteStatements::read_options`] requires.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[inline(never)]
unsafe fn publisher_stated(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    write: WriteOf,
    ext: *const zext_publisher_put_options_t,
) -> ZResult {
    let mut stated = WriteStatements::none();
    // SAFETY: the caller's.
    unsafe { stated.read_options(ext) };
    let retry = retry_shaped(stated.retry);
    // SAFETY: the caller's.
    let code =
        unsafe { crate::pubsub::publisher_door(publisher, payload, write, retry, Some(&stated)) };
    stated.finish(code)
}

/// The defaults [`zext_put_options_default`] writes.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
const PUT_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_put_options_t);

/// Fill in the default put options, nothing stated, no further than the program's
/// `struct_size` (`crate::option_defaults::write_defaults`).
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_put_options_default(options: *mut zext_put_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), PUT_DEFAULTS) };
}

/// The defaults a publisher's put's and delete's doors write.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
const PUBLISHER_WRITE_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_publisher_put_options_t);

/// The defaults [`zext_delete_options_default`] writes.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
const DELETE_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_delete_options_t);

/// Fill in the default delete options, nothing stated, no further than the program's
/// `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[no_mangle]
pub unsafe extern "C" fn zext_delete_options_default(options: *mut zext_delete_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), DELETE_DEFAULTS) };
}

/// Fill in the default options of a publisher's put, nothing stated, no further than the
/// program's `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_put_options_default(
    options: *mut zext_publisher_put_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), PUBLISHER_WRITE_DEFAULTS) };
}

/// Fill in the default options of a publisher's delete, nothing stated, no further than the
/// program's `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_delete_options_default(
    options: *mut zext_publisher_delete_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), PUBLISHER_WRITE_DEFAULTS) };
}

/// `z_put` with `ext` stated beside its options: its QoS over the options' for this put, the set
/// of links it is sent on, its retry, its attachment where the options carry none (`Z_EINVAL` for
/// both, both spent), the one node it goes to, and the report written before the door returns.
/// The set and the retry are admitted as their capabilities' doors admit them
/// (`crate::link_sets`, `crate::publish_retry`). NULL `ext` is `z_put`.
///
/// # Safety
/// As `z_put`'s; `ext` null or as `WriteStatements::read_options` requires.
#[cfg(any(
    feature = "publication-options",
    feature = "publish-retry",
    feature = "switch-doors"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_put(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *const crate::pubsub::z_put_options_t,
    ext: *const zext_put_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            let mut stated = WriteStatements::none();
            stated.read_options(ext);
            write_stated((zs, keyexpr), payload, WriteOf::put(options), stated)
        }
    })
}

/// `z_delete` with `ext` stated beside its options, an attachment and, in a build with
/// `publication-reached-targets`, the set of links it is sent on among them. NULL `ext` is
/// `z_delete`.
///
/// # Safety
/// As `z_delete`'s; `ext` null or as `WriteStatements::read_options` requires.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[no_mangle]
pub unsafe extern "C" fn zext_delete(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    options: *const crate::pubsub::z_delete_options_t,
    ext: *const zext_delete_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            let mut stated = WriteStatements::none();
            stated.read_options(ext);
            write_stated(
                (zs, keyexpr),
                core::ptr::null_mut(),
                WriteOf::delete(options),
                stated,
            )
        }
    })
}

/// `z_publisher_put` with `ext` stated beside its options: its QoS over the publisher's for this
/// put alone, the publisher keeping its own, its retry, admitted by the policy the publisher kept
/// from its session, and `ZEXT_SEND_HELD_BACK` reported for a put the publisher's filter held
/// back. A destination is `ZEXT_ERR_UNSUPPORTED` (the module doc). NULL `ext` is
/// `z_publisher_put`.
///
/// # Safety
/// As `z_publisher_put`'s; `ext` null or as `WriteStatements::read_options` requires.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_put(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *const crate::pubsub::z_publisher_put_options_t,
    ext: *const zext_publisher_put_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { publisher_stated(publisher, payload, WriteOf::publisher_put(options), ext) }
    })
}

/// `z_publisher_delete` with `ext` stated beside its options, an attachment among them. NULL
/// `ext` is `z_publisher_delete`.
///
/// # Safety
/// As `z_publisher_delete`'s; `ext` null or as `WriteStatements::read_options` requires.
#[cfg(any(feature = "publication-options", feature = "publish-retry"))]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_delete(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    options: *const crate::pubsub::z_publisher_delete_options_t,
    ext: *const zext_publisher_delete_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            publisher_stated(
                publisher,
                core::ptr::null_mut(),
                WriteOf::publisher_delete(options),
                ext,
            )
        }
    })
}

/// The one node a publisher is declared for, as a door hands it to the declaration body it shares
/// with `z_declare_publisher`: what `zext_declare_publisher` stated and the session's
/// `targeted-publication` policy admitted, or the code its options' refusal answers, which the
/// body answers once it has consumed what the call moved in. Every other door hands
/// [`DoorNode::NONE`]; a build without the door keeps no byte of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DoorNode {
    #[cfg(any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    ))]
    stated: Result<Option<SessionZid>, ZResult>,
}

impl DoorNode {
    /// No node: what every upstream door hands, a publisher for every node.
    pub(crate) const NONE: Self = Self {
        #[cfg(any(
            feature = "publication-options",
            feature = "publisher-metadata",
            feature = "switch-doors"
        ))]
        stated: Ok(None),
    };

    /// What `zext_declare_publisher` admitted, or the code it was refused with.
    #[cfg(any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    ))]
    pub(crate) const fn of(stated: Result<Option<SessionZid>, ZResult>) -> Self {
        Self { stated }
    }

    /// The node the publisher is declared for, or the code the door answers, before anything is
    /// declared: none in a build without the door, which states none.
    pub(crate) const fn admitted(
        self,
    ) -> Result<Option<wz_session_core::session_zid::SessionZid>, ZResult> {
        #[cfg(any(
            feature = "publication-options",
            feature = "publisher-metadata",
            feature = "switch-doors"
        ))]
        {
            self.stated
        }
        #[cfg(not(any(
            feature = "publication-options",
            feature = "publisher-metadata",
            feature = "switch-doors"
        )))]
        {
            let _ = self;
            Ok(None)
        }
    }
}

/// How a declaration's set of links is read, bits of `ZEXT_LINK_RULE_*` (`entity-link-rules`): zero
/// for the reading with no rule. Each struct that states one is a build's with these features.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
pub type zext_link_rule_t = u16;

/// What a publisher's declaration states beside its upstream options (`zext_declare_publisher`),
/// read from a struct the program sized (`crate::sized_in`), each member's zero its absent value:
/// properties of the publisher fixed for its life, which no change of its settings moves. The
/// reserved members keep the struct free of padding on every target and are zero.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
#[repr(C)]
pub struct zext_publisher_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero; `struct_size` takes 8 bytes on every target.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The links every write of the publisher is sent on; no slot for every link.
    pub links: crate::link_slots::zext_link_set_t,
    /// The one node every write of the publisher goes to, BORROWED for the call; null for every
    /// node.
    pub destination: *const crate::zid::z_id_t,
    /// Zero; the members a program built before `schema_capacity` has end on an 8-byte boundary on
    /// every target.
    pub reserved_tail: [u8; 8 - core::mem::size_of::<usize>()],
    /// The most bytes of the schema of an encoding the publisher's metadata may be changed to
    /// (`crate::publisher_metadata`), reserved as it is declared.
    pub schema_capacity: u32,
    /// The most bytes of an attachment its metadata may be changed to, reserved as it is declared.
    pub attachment_capacity: u32,
    /// The matching listeners of the publisher's reserved of the session's as it is declared.
    pub matching_listeners: u32,
    /// Zero.
    pub reserved_end: u32,
    /// How `links` is read (`ZEXT_LINK_RULE_*`, `entity-link-rules`); zero for the reading with
    /// no rule, which a struct of a program built before the member reads.
    pub link_rule: zext_link_rule_t,
    /// Zero.
    pub reserved_rule: [u8; 6],
}

#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
impl Default for zext_publisher_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: crate::link_slots::zext_link_set_t { slots: 0 },
            destination: core::ptr::null(),
            reserved_tail: [0; 8 - core::mem::size_of::<usize>()],
            schema_capacity: 0,
            attachment_capacity: 0,
            matching_listeners: 0,
            reserved_end: 0,
            link_rule: 0,
            reserved_rule: [0; 6],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: no slot,
// a null destination, no room for metadata, no listener reserved and no rule. The members
// from `schema_capacity` on were added past the struct as it was made.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
crate::sized_in::sized_in!(unsafe zext_publisher_options_t, reserved: [
    reserved_size,
    reserved_tail,
    reserved_end,
    reserved_rule,
]);

/// The node `destination` names, admitted by `policy`, the snapshot of the session the
/// publisher is declared on: `None` for no destination, whatever the policy; `Z_EINVAL` for
/// an all-zero id, which names no node; `ZEXT_ERR_POLICY_OFF` while `targeted-publication` is off.
///
/// # Safety
/// `destination` is null or a readable id.
#[cfg(feature = "publication-options")]
unsafe fn declared_node(
    destination: *const z_id_t,
    policy: &SessionPolicy,
) -> Result<Option<SessionZid>, ZResult> {
    // SAFETY: the caller's.
    let Some(id) = (unsafe { destination.as_ref() }) else {
        return Ok(None);
    };
    let node = node_of(id)?;
    wz_session_core::peer_target::admit_publication_by(Some(node.as_slice()), policy)
        .map_err(target_refusal)?;
    Ok(Some(node))
}

/// The node `destination` names, admitted on the session `zs` names: no node for a null one;
/// `Z_ERR_NULL` for a node stated on no session. A build without `publication-options` refused a
/// node before it is handed here.
///
/// # Safety
/// `zs` is null or a live loaned session, and `destination` null or a readable id.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
unsafe fn node_on(
    zs: *const crate::session::z_loaned_session_t,
    destination: *const crate::zid::z_id_t,
) -> Result<Option<SessionZid>, ZResult> {
    #[cfg(feature = "publication-options")]
    {
        if destination.is_null() {
            return Ok(None);
        }
        // SAFETY: the caller's.
        let Some(handle) = (unsafe { crate::session::session_handle(zs) }) else {
            return Err(Z_ERR_NULL);
        };
        // SAFETY: the caller's: the destination is a readable id.
        unsafe { declared_node(destination, &handle.ext.policy) }
    }
    #[cfg(not(feature = "publication-options"))]
    {
        let _ = (zs, destination);
        Ok(None)
    }
}

/// What the options at `ext` state, read under the sized-struct rule and admitted on the session
/// `zs` names, as the door hands them to the declaration body: nothing stated for a null
/// `ext`; the size rule's code, and `ZEXT_ERR_UNSUPPORTED` for a reserved byte set or a member
/// whose capability the build lacks (the set without `switch-doors`, the node without
/// `publication-options`, room for metadata or a listener reserved without
/// `publisher-metadata`), handed as the node's refusal.
///
/// # Safety
/// `zs` is null or a live loaned session, and `ext` null or as [`zext_declare_publisher`]
/// requires.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
unsafe fn declared_on(
    zs: *const crate::session::z_loaned_session_t,
    ext: *const zext_publisher_options_t,
) -> (crate::door_links::DoorLinks, DoorNode, PublisherRoom) {
    use crate::door_links::DoorLinks;
    let refused = |code| {
        (
            DoorLinks::NONE,
            DoorNode::of(Err(code)),
            PublisherRoom::NONE,
        )
    };
    if ext.is_null() {
        return (DoorLinks::NONE, DoorNode::NONE, PublisherRoom::NONE);
    }
    // SAFETY: the caller's.
    let read = match unsafe { crate::sized_in::read_in(ext) } {
        Ok(read) => read,
        Err(code) => return refused(code),
    };
    let reserved = read
        .reserved_size
        .iter()
        .chain(&read.reserved_tail)
        .chain(&read.reserved_rule)
        .any(|byte| *byte != 0)
        || read.reserved_end != 0;
    let lacking = (cfg!(not(feature = "switch-doors"))
        && (read.links.slots != 0 || read.link_rule != 0))
        || (cfg!(not(feature = "publication-options")) && !read.destination.is_null())
        || (cfg!(not(feature = "publisher-metadata"))
            && (
                read.schema_capacity,
                read.attachment_capacity,
                read.matching_listeners,
            ) != (0, 0, 0));
    if reserved || lacking {
        return refused(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    // SAFETY: the caller's.
    unsafe {
        let room = PublisherRoom {
            #[cfg(feature = "publisher-metadata")]
            metadata: crate::publisher_record::MetadataRoom {
                schema: read.schema_capacity,
                attachment: read.attachment_capacity,
            },
            #[cfg(feature = "publisher-metadata")]
            matching_listeners: read.matching_listeners,
        };
        (
            stated_links(zs, read.links, read.link_rule),
            DoorNode::of(node_on(zs, read.destination)),
            room,
        )
    }
}

/// What a publisher's door reserves of the session for the publisher it declared: nothing in a build
/// without `publisher-metadata`, which refuses a door that states any (`declared_on`).
// Its door's alone, so no other declaration walks past it and this one calls it where it runs.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
#[derive(Clone, Copy)]
struct PublisherRoom {
    /// The room the publisher is to have for its metadata.
    #[cfg(feature = "publisher-metadata")]
    metadata: crate::publisher_record::MetadataRoom,
    /// The matching listeners reserved for the publisher.
    #[cfg(feature = "publisher-metadata")]
    matching_listeners: u32,
}

#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
impl PublisherRoom {
    /// No room and no listener.
    const NONE: Self = Self {
        #[cfg(feature = "publisher-metadata")]
        metadata: crate::publisher_record::MetadataRoom::NONE,
        #[cfg(feature = "publisher-metadata")]
        matching_listeners: 0,
    };

    /// Reserve it for the publisher the session `zs` names declared into `publisher`: `Z_OK`, or
    /// the refusal's code where the session has none left, the publisher then gone as it came and
    /// its block null.
    ///
    /// # Safety
    /// `zs` is a live loaned session, and `publisher` the block a declaration on it just wrote.
    #[cfg(feature = "publisher-metadata")]
    #[inline(always)]
    unsafe fn reserve(
        self,
        zs: *const crate::session::z_loaned_session_t,
        publisher: *mut crate::pubsub::z_owned_publisher_t,
    ) -> ZResult {
        if self.metadata == crate::publisher_record::MetadataRoom::NONE
            && self.matching_listeners == 0
        {
            return Z_OK;
        }
        // SAFETY: the caller's.
        let (session, handle) = unsafe {
            (
                crate::session::session_handle(zs),
                crate::entity_handle::handle_at::<crate::write_filter::WriteFilter>(
                    publisher.cast(),
                ),
            )
        };
        let (Some(session), Some(handle)) = (session, handle) else {
            return Z_OK;
        };
        let (filter, engine) = (handle.entity(), crate::session::engine_held(session));
        let reserved = crate::publisher_record::Record::reserve(filter, engine, self.metadata)
            .and_then(|()| filter.reserve_listeners(engine, self.matching_listeners));
        match reserved {
            Ok(()) => Z_OK,
            Err(code) => {
                core::hint::cold_path();
                // SAFETY: the caller's: the block holds the publisher declared, which nothing else
                // reaches yet.
                unsafe { crate::z_publisher_drop(crate::z_publisher_move(publisher)) };
                code
            }
        }
    }
}

/// The set `links` read by the rule of `rule`, admitted on the session `zs` names, as a
/// declaring door admits them (`crate::link_sets::ruled_on`), for an entity that hears nothing. A
/// build without `switch-doors` refused both before it is handed here.
///
/// # Safety
/// `zs` is null or a live loaned session.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
unsafe fn stated_links(
    zs: *const crate::session::z_loaned_session_t,
    links: zext_link_set_t,
    rule: zext_link_rule_t,
) -> crate::door_links::DoorLinks {
    #[cfg(feature = "switch-doors")]
    {
        // SAFETY: the caller's.
        unsafe { crate::link_sets::ruled_on(zs, links, rule, false) }
    }
    #[cfg(not(feature = "switch-doors"))]
    {
        let _ = (zs, links, rule);
        crate::door_links::DoorLinks::NONE
    }
}

/// The defaults [`zext_publisher_options_default`] writes.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
const PUBLISHER_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_publisher_options_t);

/// Fill in the default publisher options, nothing stated, no further than the program's
/// `struct_size` (`crate::option_defaults::write_defaults`).
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_options_default(options: *mut zext_publisher_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), PUBLISHER_DEFAULTS) };
}

/// `z_declare_publisher` with `ext` stated beside its options: a row of the one declaration body
/// (`crate::door::declare_stated`), as its upstream door is. A set of links limits every put
/// and delete of the publisher to those links, which its write filter keeps, admitted as
/// `crate::link_sets` admits a set. A destination makes every put and delete of the publisher go
/// to that node's link alone, to no group and to none of the session's own subscribers, and its
/// write filter and matching listeners count that node's subscribers alone; its locality is then
/// `Z_LOCALITY_REMOTE` (`Z_EINVAL` for options declaring it for the session's own subscribers
/// alone). Admitted by the session's `targeted-publication` policy (`ZEXT_ERR_POLICY_OFF` while it
/// is off); an engine that cannot address a publisher refuses it with `ZEXT_ERR_UNSUPPORTED`.
/// Room for metadata is reserved in the session, whose refusal of it refuses the declaration.
/// NULL `ext` is `z_declare_publisher`. The options' moved encoding is consumed on every path once
/// `publisher` is a valid out-parameter, and a refused declaration leaves `publisher` null.
///
/// # Safety
/// As `z_declare_publisher`'s; `ext` null or a struct of `struct_size` readable bytes whose
/// destination is null or a readable id.
#[cfg(any(
    feature = "publication-options",
    feature = "publisher-metadata",
    feature = "switch-doors"
))]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_publisher(
    zs: *const crate::session::z_loaned_session_t,
    publisher: *mut crate::pubsub::z_owned_publisher_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    options: *const crate::pubsub::z_publisher_options_t,
    ext: *const zext_publisher_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let (links, node, room) = unsafe { declared_on(zs, ext) };
        // SAFETY: the caller's.
        let declared = unsafe {
            crate::door::declare_stated(
                &crate::pubsub::PUBLISHER,
                crate::pubsub::PUBLISHER_MOVES,
                zs,
                publisher.cast(),
                keyexpr,
                core::ptr::null_mut(),
                options.cast(),
                crate::door::Stated {
                    links: &links,
                    node: &node,
                },
            )
        };
        #[cfg(feature = "publisher-metadata")]
        if declared == Z_OK {
            // SAFETY: the declaration went ahead, so the session is live and the block written.
            return unsafe { room.reserve(zs, publisher) };
        }
        #[cfg(not(feature = "publisher-metadata"))]
        let _ = room;
        declared
    })
}

#[cfg(test)]
mod door_node {
    use super::*;

    /// An upstream door states no node. Turned red by a `NONE` that holds a node or a refusal.
    #[test]
    fn an_upstream_door_states_no_node() {
        assert_eq!(DoorNode::NONE.admitted(), Ok(None));
    }

    /// A door's admitted node and its refusal are handed on as they were made. Turned red by an
    /// `of` that drops either.
    #[cfg(any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    ))]
    #[test]
    fn a_doors_node_and_its_refusal_are_handed_on() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        assert_eq!(DoorNode::of(Ok(Some(node))).admitted(), Ok(Some(node)));
        assert_eq!(
            DoorNode::of(Err(crate::result::ZEXT_ERR_POLICY_OFF)).admitted(),
            Err(crate::result::ZEXT_ERR_POLICY_OFF)
        );
    }
}

/// The options of a publisher's declaration, in every build that has its door.
#[cfg(all(
    test,
    any(
        feature = "publication-options",
        feature = "publisher-metadata",
        feature = "switch-doors"
    )
))]
mod publisher_options {
    use super::*;
    use crate::result::Z_OK;

    /// `taken` where the build has the capability, `ZEXT_ERR_UNSUPPORTED` where it has not.
    fn where_built(built: bool, taken: ZResult) -> ZResult {
        if built {
            taken
        } else {
            crate::result::ZEXT_ERR_UNSUPPORTED
        }
    }

    /// What the declaring door hands its body for the options at `at`, on no session.
    fn declared(at: *const zext_publisher_options_t) -> ZResult {
        // SAFETY: the caller's: null or a struct of its `struct_size` readable bytes.
        let (links, node, _) = unsafe { declared_on(core::ptr::null(), at) };
        links
            .admitted()
            .and(node.admitted())
            .map_or_else(|code| code, |_| Z_OK)
    }

    /// A publisher's options keep the size rule, and the default door writes nothing stated no
    /// further than the program's size; a member whose capability the build lacks, or a reserved
    /// byte, is refused with `ZEXT_ERR_UNSUPPORTED`, and one it has is admitted on the session,
    /// which a null one is not (`Z_ERR_NULL`). Turned red by a reading that skips `read_in`, or a
    /// member a build without its capability ignores.
    #[test]
    fn the_publisher_options_keep_the_size_rule() {
        crate::sized_in::the_size_rule_holds::<zext_publisher_options_t>(
            &zext_publisher_options_t::default(),
            Z_OK,
            declared,
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            PUBLISHER_DEFAULTS,
            &zext_publisher_options_t::default(),
            |a, b| {
                (a.struct_size, a.links.slots, a.destination)
                    == (b.struct_size, b.links.slots, b.destination)
                    && (a.reserved_size, a.reserved_tail) == (b.reserved_size, b.reserved_tail)
                    && (a.schema_capacity, a.attachment_capacity)
                        == (b.schema_capacity, b.attachment_capacity)
                    && (a.matching_listeners, a.reserved_end)
                        == (b.matching_listeners, b.reserved_end)
                    && (a.link_rule, a.reserved_rule) == (b.link_rule, b.reserved_rule)
            },
            |at| {
                // SAFETY: the check's buffers hold their `struct_size` bytes.
                unsafe { zext_publisher_options_default(at) }
            },
        );
        assert_eq!(
            declared(core::ptr::null()),
            Z_OK,
            "NULL is the upstream twin"
        );
        let node = crate::zid::z_id_t { id: [1; 16] };
        let addressed = zext_publisher_options_t {
            destination: &node,
            ..zext_publisher_options_t::default()
        };
        assert_eq!(
            declared(&addressed),
            where_built(
                cfg!(feature = "publication-options"),
                crate::result::Z_ERR_NULL
            )
        );
        let linked = zext_publisher_options_t {
            links: crate::link_slots::zext_link_set_t { slots: 1 },
            ..zext_publisher_options_t::default()
        };
        assert_eq!(
            declared(&linked),
            where_built(cfg!(feature = "switch-doors"), crate::result::Z_ERR_NULL)
        );
        for (schema_capacity, attachment_capacity, matching_listeners) in
            [(1, 0, 0), (0, 1, 0), (0, 0, 1)]
        {
            let roomy = zext_publisher_options_t {
                schema_capacity,
                attachment_capacity,
                matching_listeners,
                ..zext_publisher_options_t::default()
            };
            assert_eq!(
                declared(&roomy),
                where_built(cfg!(feature = "publisher-metadata"), Z_OK)
            );
            let older = zext_publisher_options_t {
                struct_size: crate::struct_bases::zext_publisher_options_t,
                ..roomy
            };
            assert_eq!(
                declared(&older),
                Z_OK,
                "a program built before the members states none"
            );
        }
        let reserved = zext_publisher_options_t {
            reserved_end: 1,
            ..zext_publisher_options_t::default()
        };
        assert_eq!(declared(&reserved), crate::result::ZEXT_ERR_UNSUPPORTED);
        let mut reserved = zext_publisher_options_t::default();
        if let Some(byte) = reserved.reserved_tail.first_mut() {
            *byte = 1;
            assert_eq!(declared(&reserved), crate::result::ZEXT_ERR_UNSUPPORTED);
        }
    }

    /// A program built before `link_rule` hands a struct of 40 bytes and is read with no rule,
    /// whatever lies past its `struct_size`; a reserved byte of the member is refused by name; a
    /// rule is refused by name in a build without its capability and read on the session where it
    /// has it, which a null one is not. Turned red by a rule read past `struct_size`, or a
    /// `reserved_rule` read as nothing.
    #[test]
    fn an_old_publisher_struct_reads_no_rule() {
        let full = zext_publisher_options_t {
            link_rule: 0xFF,
            ..zext_publisher_options_t::default()
        };
        let older = zext_publisher_options_t {
            struct_size: core::mem::offset_of!(zext_publisher_options_t, link_rule),
            ..full
        };
        // SAFETY: a live struct of its `struct_size` bytes, no session.
        let (links, node, _) = unsafe { declared_on(core::ptr::null(), &older) };
        assert_eq!(
            links.admitted(),
            Ok(wz_session_core::link_restriction::LinkRestriction::Any)
        );
        assert_eq!(node.admitted(), Ok(None));
        let reserved = zext_publisher_options_t {
            reserved_rule: [0, 0, 0, 0, 0, 1],
            ..zext_publisher_options_t::default()
        };
        assert_eq!(declared(&reserved), crate::result::ZEXT_ERR_UNSUPPORTED);
        let ruled = zext_publisher_options_t {
            // `ZEXT_LINK_RULE_PATH_AND_PEERS`, spelled so a build without rules reads it too.
            link_rule: 1,
            ..zext_publisher_options_t::default()
        };
        assert_eq!(
            declared(&ruled),
            where_built(
                cfg!(feature = "entity-link-rules"),
                crate::result::Z_ERR_NULL
            ),
            "a rule is read on its session"
        );
    }

    /// The struct has no padding on the target, and the members it was made with end where they
    /// did, so a program built before the others hands a struct this build reads. Turned red by a
    /// member whose width leaves a hole, or one moved into the base.
    #[test]
    fn the_publisher_options_have_no_padding() {
        use core::mem::{offset_of, size_of};
        assert_eq!(offset_of!(zext_publisher_options_t, links), 8);
        assert_eq!(offset_of!(zext_publisher_options_t, destination), 16);
        assert_eq!(offset_of!(zext_publisher_options_t, schema_capacity), 24);
        assert_eq!(
            offset_of!(zext_publisher_options_t, attachment_capacity),
            28
        );
        assert_eq!(offset_of!(zext_publisher_options_t, matching_listeners), 32);
        assert_eq!(offset_of!(zext_publisher_options_t, link_rule), 40);
        assert_eq!(offset_of!(zext_publisher_options_t, reserved_rule), 42);
        assert_eq!(size_of::<zext_publisher_options_t>(), 48);
        assert_eq!(crate::struct_bases::zext_publisher_options_t, 24);
    }
}

/// The options of every door of this module, in every build that has the door.
#[cfg(all(
    test,
    any(
        feature = "publication-options",
        feature = "publish-retry",
        feature = "switch-doors"
    )
))]
mod members {
    use super::*;

    /// What reading `at` answers once admitted on a session of the default policy.
    fn answer_at<T: WriteOptions>(at: *const T) -> ZResult {
        // SAFETY: the caller's: null or a live struct of its `struct_size` bytes, holding no
        // pointer but those the test set.
        let stated = unsafe { WriteStatements::of(at) };
        stated
            .admitted(false, Some(&SessionPolicy::defaults()))
            .map_or_else(|code| code, |()| Z_OK)
    }

    /// What reading `options` answers, as [`answer_at`].
    fn answer<T: WriteOptions>(options: &T) -> ZResult {
        answer_at(options)
    }

    /// A build without `publication-targets` reads no set: one past the struct it knows is
    /// `ZEXT_ERR_UNSUPPORTED` by the sized-struct rule, and the CONTROL, the same longer struct
    /// stating no set, is read as this build's. Turned red by a build that sends a write to every
    /// node where it was asked for a set of them.
    #[cfg(not(feature = "publication-targets"))]
    #[test]
    fn a_build_without_sets_of_nodes_refuses_one() {
        #[repr(C)]
        struct Later {
            options: zext_put_options_t,
            targets: *const z_id_t,
            target_count: usize,
        }
        let set = [z_id_t { id: [0xa1; 16] }];
        let later = |targets: *const z_id_t, target_count: usize| Later {
            options: zext_put_options_t {
                struct_size: core::mem::size_of::<Later>(),
                ..zext_put_options_t::default()
            },
            targets,
            target_count,
        };
        let addressed = later(set.as_ptr(), set.len());
        assert_eq!(
            answer_at(core::ptr::from_ref(&addressed).cast::<zext_put_options_t>()),
            ZEXT_ERR_UNSUPPORTED
        );
        let control = later(core::ptr::null(), 0);
        assert_eq!(
            answer_at(core::ptr::from_ref(&control).cast::<zext_put_options_t>()),
            Z_OK
        );
    }

    /// `taken` where the build has the capability, `ZEXT_ERR_UNSUPPORTED` where it has not.
    fn where_built(built: bool, taken: ZResult) -> ZResult {
        if built {
            taken
        } else {
            ZEXT_ERR_UNSUPPORTED
        }
    }

    /// Each member of a put is refused with `ZEXT_ERR_UNSUPPORTED` where the build lacks its
    /// capability, and read where it has it; a reserved byte set is refused in every build, and
    /// the set and the retry are handed to the door only from options read whole. Turned red by
    /// a member a build without its capability ignores (`lacks_capability`), or a set handed on
    /// from options that were refused.
    #[test]
    fn a_member_of_a_capability_the_build_lacks_is_refused() {
        let qos = zext_put_options_t {
            qos: zext_qos_t {
                stated: ZEXT_QOS_PRIORITY,
                priority: 2,
                ..zext_qos_t::default()
            },
            ..zext_put_options_t::default()
        };
        assert_eq!(
            answer(&qos),
            where_built(cfg!(feature = "publication-options"), Z_OK)
        );
        let node = z_id_t { id: [1; 16] };
        let addressed = zext_put_options_t {
            destination: &node,
            ..zext_put_options_t::default()
        };
        assert_eq!(
            answer(&addressed),
            where_built(
                cfg!(feature = "publication-options"),
                crate::result::ZEXT_ERR_POLICY_OFF
            ),
            "the default policy admits no destination"
        );
        let retried = zext_put_options_t {
            retry: zext_retry_t {
                attempts: 3,
                delay_us: 5,
            },
            ..zext_put_options_t::default()
        };
        assert_eq!(
            answer(&retried),
            where_built(cfg!(feature = "publish-retry"), Z_OK)
        );
        let linked = zext_put_options_t {
            links: zext_link_set_t { slots: 1 },
            ..zext_put_options_t::default()
        };
        assert_eq!(
            answer(&linked),
            where_built(cfg!(feature = "switch-doors"), Z_OK)
        );
        // SAFETY: a live struct of its size, every pointer null.
        let handed = unsafe { WriteStatements::of(core::ptr::from_ref(&linked)) };
        assert_eq!(
            handed.links.slots,
            u64::from(cfg!(feature = "switch-doors")),
            "the set is handed on from options read whole alone"
        );
        let mut reserved = zext_put_options_t::default();
        if let Some(byte) = reserved.reserved_tail.first_mut() {
            *byte = 1;
            assert_eq!(answer(&reserved), ZEXT_ERR_UNSUPPORTED);
        }
        // SAFETY: a null struct is the case under test.
        let none = unsafe { WriteStatements::of(core::ptr::null::<zext_put_options_t>()) };
        assert_eq!((none.links.slots, none.retry), (0, zext_retry_t::default()));
        assert_eq!(
            none.admitted(false, None),
            Ok(()),
            "NULL is the upstream twin"
        );
    }

    /// The attachment is spent whenever the struct is read, in a build that sends it and in one
    /// that refuses it. Turned red by an attachment a refusal leaves unspent.
    #[test]
    fn the_attachment_is_spent_in_every_build() {
        // SAFETY: an owned slot of zero bytes is the null one.
        let mut bytes: crate::abi::z_owned_bytes_t = unsafe { core::mem::zeroed() };
        // SAFETY: a fresh owned slot and a NUL-terminated text.
        let code = unsafe { crate::bytes::z_bytes_copy_from_str(&mut bytes, c"att".as_ptr()) };
        assert_eq!(code, Z_OK);
        let options = zext_put_options_t {
            // SAFETY: the owned bytes live through the read.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut bytes) },
            ..zext_put_options_t::default()
        };
        assert_eq!(
            answer(&options),
            where_built(cfg!(feature = "publication-options"), Z_OK)
        );
        assert!(bytes.handle.is_null(), "the attachment is spent");
    }

    /// The put options are read under the sized-struct rule, and the default door writes nothing
    /// stated no further than the program's size. Turned red by a reading that skips `read_in`,
    /// or a default that states a member.
    #[test]
    fn the_put_options_keep_the_size_rule() {
        crate::sized_in::the_size_rule_holds::<zext_put_options_t>(
            &zext_put_options_t::default(),
            Z_OK,
            answer_at,
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            PUT_DEFAULTS,
            &zext_put_options_t::default(),
            |a, b| {
                (a.struct_size, a.qos, a.links.slots, a.retry)
                    == (b.struct_size, b.qos, b.links.slots, b.retry)
                    && (a.destination, a.attachment, a.report)
                        == (b.destination, b.attachment, b.report)
                    && (a.reserved_size, a.reserved_tail) == (b.reserved_size, b.reserved_tail)
                    && same_targets(a.members(), b.members())
            },
            |at| {
                // SAFETY: the check's buffers hold their `struct_size` bytes.
                unsafe { zext_put_options_default(at) }
            },
        );
    }

    /// The set of nodes two writes' options name, compared; always the same in a build that reads
    /// none.
    fn same_targets(a: WriteMembers, b: WriteMembers) -> bool {
        #[cfg(feature = "publication-targets")]
        {
            #[cfg(feature = "publication-reached-targets")]
            let same_mode = a.targets_mode == b.targets_mode;
            #[cfg(not(feature = "publication-reached-targets"))]
            let same_mode = true;
            same_mode && (a.targets, a.target_count) == (b.targets, b.target_count)
        }
        #[cfg(not(feature = "publication-targets"))]
        {
            let _ = (a, b);
            true
        }
    }

    /// Every door's options are read where its own struct holds them, the set of links of a put
    /// among them. Turned red by a form whose struct is not the door's, or a reading that takes a
    /// put's members for a delete's.
    #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
    #[test]
    fn every_door_reads_its_own_struct() {
        let qos = zext_qos_t {
            stated: u32::from(cfg!(feature = "publication-options")),
            congestion_control: 1,
            priority: 2,
            reliability: 1,
            is_express: 3,
        };
        let retry = if cfg!(feature = "publish-retry") {
            zext_retry_t {
                attempts: 4,
                delay_us: 5,
            }
        } else {
            zext_retry_t::default()
        };
        #[cfg(feature = "publication-options")]
        let stated = {
            use wz_session_core::qos::{OwnLevels, QosLevels};
            let laid = StatedLevels::NONE.with_congestion(
                crate::qos::congestion_of(1).expect("the value of a pico congestion control"),
            );
            assert_ne!(laid.over(0), QosLevels::of_bits(0).to_bits());
            OwnLevels::of_bits(laid.over(0))
        };
        macro_rules! reads {
            ($options:ident) => {{
                let options = $options {
                    qos,
                    retry,
                    ..$options::default()
                };
                // SAFETY: a live struct of its size, every pointer null.
                let handed = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
                assert!(handed.read_whole());
                assert_eq!(handed.retry, retry);
                #[cfg(feature = "publication-options")]
                {
                    assert_eq!(handed.own_levels(0), stated);
                    assert!(handed.destination().is_none() && handed.report.is_none());
                }
            }};
        }
        reads!(zext_put_options_t);
        reads!(zext_delete_options_t);
        reads!(zext_publisher_put_options_t);
        let linked = zext_put_options_t {
            links: zext_link_set_t {
                slots: u64::from(cfg!(feature = "switch-doors")),
            },
            retry,
            ..zext_put_options_t::default()
        };
        // SAFETY: as above.
        let handed = unsafe { WriteStatements::of(core::ptr::from_ref(&linked)) };
        assert!(handed.read_whole());
        assert_eq!((handed.links, handed.retry), (linked.links, retry));
        // A delete's set lies past the members a program built before it has, which states none.
        #[cfg(feature = "publication-reached-targets")]
        {
            let mut linked = zext_delete_options_t {
                links: zext_link_set_t {
                    slots: u64::from(cfg!(feature = "switch-doors")),
                },
                ..zext_delete_options_t::default()
            };
            // SAFETY: as above.
            let handed = unsafe { WriteStatements::of(core::ptr::from_ref(&linked)) };
            assert!(handed.read_whole());
            assert_eq!(handed.links, linked.links);
            linked.struct_size = core::mem::offset_of!(zext_delete_options_t, links);
            // SAFETY: as above, its size the one a program built before the set states.
            let handed = unsafe { WriteStatements::of(core::ptr::from_ref(&linked)) };
            assert!(handed.read_whole());
            assert_eq!(handed.links.slots, 0);
            // A publisher's write has no such member: the same bytes are past its struct.
            linked.struct_size = core::mem::size_of::<zext_delete_options_t>();
            linked.links.slots = 1;
            let at = core::ptr::from_ref(&linked).cast::<zext_publisher_put_options_t>();
            assert_eq!(answer_at(at), ZEXT_ERR_UNSUPPORTED);
        }
    }

    /// Options are read where they lie, and one laid at no address a struct of theirs has, or
    /// shorter than this build's, is read over zeros: each states the same. Turned red by a
    /// reading that takes a shorter struct for a whole one, or that reads the zeros alone.
    #[test]
    fn options_are_read_wherever_they_lie() {
        use core::mem::size_of;
        let options = zext_put_options_t {
            links: zext_link_set_t {
                slots: u64::from(cfg!(feature = "switch-doors")),
            },
            retry: zext_retry_t {
                attempts: u32::from(cfg!(feature = "publish-retry")),
                delay_us: 0,
            },
            ..zext_put_options_t::default()
        };
        const OWN: usize = size_of::<zext_put_options_t>();
        const BASE: usize = crate::struct_bases::zext_put_options_t;
        #[repr(C, align(8))]
        struct Room([u8; OWN + 1]);
        for (at, size) in [(0, OWN), (1, OWN), (0, BASE), (1, BASE)] {
            // Bytes past a shorter struct that would state members, were they read.
            let mut room = Room([1; OWN + 1]);
            // SAFETY: `size` bytes of a live struct into a room of one byte more than it.
            let stated = unsafe {
                let laid = room.0.as_mut_ptr().add(at);
                core::ptr::copy_nonoverlapping(core::ptr::from_ref(&options).cast(), laid, size);
                laid.cast::<usize>().write_unaligned(size);
                WriteStatements::of(laid.cast_const().cast::<zext_put_options_t>())
            };
            assert!(stated.read_whole(), "{size} bytes at {at}");
            assert_eq!((stated.links, stated.retry), (options.links, options.retry));
        }
    }

    /// A write that states no more than levels and a report of it is asked of its publisher's plan
    /// before anything is made of it, and one that states a retry, or is refused, is not. Turned red
    /// by a plan asked for what it does not carry.
    #[test]
    fn a_write_of_levels_alone_is_told_from_one_that_states_more() {
        let alone = |options: &zext_put_options_t| {
            // SAFETY: a live struct of its size, every pointer null.
            unsafe { WriteStatements::of(core::ptr::from_ref(options)) }.levels_alone()
        };
        assert!(alone(&zext_put_options_t::default()));
        let leveled = zext_put_options_t {
            qos: zext_qos_t {
                stated: ZEXT_QOS_EXPRESS,
                is_express: 1,
                ..zext_qos_t::default()
            },
            ..zext_put_options_t::default()
        };
        assert_eq!(alone(&leveled), cfg!(feature = "publication-options"));
        #[cfg(feature = "publication-options")]
        {
            let mut report = zext_send_report_t {
                struct_size: core::mem::size_of::<zext_send_report_t>(),
                outcome: ZEXT_SEND_SENT,
                reserved: [0; 7],
            };
            let reported = zext_put_options_t {
                report: &mut report,
                ..leveled
            };
            assert!(alone(&reported), "its own report");
        }
        let retried = zext_put_options_t {
            retry: zext_retry_t {
                attempts: 1,
                delay_us: 0,
            },
            ..zext_put_options_t::default()
        };
        assert!(!alone(&retried), "its retry, or its refusal");
        let unnamed = zext_put_options_t {
            qos: zext_qos_t {
                stated: 1 << 4,
                ..zext_qos_t::default()
            },
            ..zext_put_options_t::default()
        };
        assert!(!alone(&unnamed), "refused");
    }

    /// The members a delete's and a publisher's write share, compared.
    #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
    fn same_write(a: WriteMembers, b: WriteMembers) -> bool {
        same_targets(a, b)
            && (a.qos, a.retry, a.destination) == (b.qos, b.retry, b.destination)
            && (a.attachment, a.report) == (b.attachment, b.report)
    }

    /// The options of a delete and of a publisher's put and delete keep the size rule as a put's
    /// do. Turned red by one of them read past its `struct_size`, or a default that states a
    /// member.
    #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
    #[test]
    fn the_other_write_options_keep_the_size_rule() {
        crate::sized_in::the_size_rule_holds::<zext_delete_options_t>(
            &zext_delete_options_t::default(),
            Z_OK,
            answer_at,
        );
        crate::sized_in::the_size_rule_holds::<zext_publisher_put_options_t>(
            &zext_publisher_put_options_t::default(),
            Z_OK,
            answer_at,
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            DELETE_DEFAULTS,
            &zext_delete_options_t::default(),
            |a, b| a.struct_size == b.struct_size && same_write(a.members(), b.members()),
            |at| {
                // SAFETY: the check's buffers hold their `struct_size` bytes.
                unsafe { zext_delete_options_default(at) }
            },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            PUBLISHER_WRITE_DEFAULTS,
            &zext_publisher_put_options_t::default(),
            |a, b| a.struct_size == b.struct_size && same_write(a.members(), b.members()),
            |at| {
                // SAFETY: as above.
                unsafe { zext_publisher_put_options_default(at) }
            },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            PUBLISHER_WRITE_DEFAULTS,
            &zext_publisher_delete_options_t::default(),
            |a, b| a.struct_size == b.struct_size && same_write(a.members(), b.members()),
            |at| {
                // SAFETY: as above.
                unsafe { zext_publisher_delete_options_default(at) }
            },
        );
    }

    /// No struct has padding on the target, so a member a later library adds lies past the bytes
    /// of this one. Turned red by a member whose width leaves a hole.
    #[test]
    fn the_structs_have_no_padding() {
        use core::mem::{offset_of, size_of};
        let word = size_of::<*const u8>();
        assert_eq!(
            size_of::<zext_send_report_t>(),
            offset_of!(zext_send_report_t, reserved) + 7
        );
        assert_eq!(offset_of!(zext_send_report_t, outcome), size_of::<usize>());
        assert_eq!(
            size_of::<zext_qos_t>(),
            offset_of!(zext_qos_t, is_express) + 1
        );
        assert_eq!(size_of::<zext_retry_t>(), 8);
        assert_eq!(offset_of!(zext_put_options_t, qos), 8);
        assert_eq!(offset_of!(zext_put_options_t, links), 16);
        assert_eq!(offset_of!(zext_put_options_t, retry), 24);
        assert_eq!(offset_of!(zext_put_options_t, destination), 32);
        assert_eq!(offset_of!(zext_put_options_t, attachment), 32 + word);
        assert_eq!(offset_of!(zext_put_options_t, report), 32 + 2 * word);
        assert_eq!(offset_of!(zext_put_options_t, reserved_tail), 32 + 3 * word);
        // The set of nodes lies past the base, a pointer and a count.
        #[cfg(feature = "publication-targets")]
        let set = {
            assert_eq!(
                offset_of!(zext_put_options_t, targets),
                32 + 3 * word + (8 - word)
            );
            assert_eq!(
                offset_of!(zext_put_options_t, target_count),
                32 + 4 * word + (8 - word)
            );
            2 * word
        };
        #[cfg(not(feature = "publication-targets"))]
        let set = 0;
        // Past the set, the fallback and its reserved bytes, then the report of each send and its
        // reserved bytes, 8 bytes on every target.
        #[cfg(feature = "publication-fallback")]
        let fallback = {
            let at = 32 + 3 * word + (8 - word) + set;
            assert_eq!(offset_of!(zext_put_options_t, fallback), at);
            assert_eq!(offset_of!(zext_put_options_t, link_report), at + 8);
            16
        };
        #[cfg(not(feature = "publication-fallback"))]
        let fallback = 0;
        // Past the fallback's, how the set is sent and its reserved bytes.
        #[cfg(feature = "publication-reached-targets")]
        let fallback = {
            assert_eq!(
                offset_of!(zext_put_options_t, targets_mode),
                32 + 3 * word + (8 - word) + set + fallback
            );
            assert_eq!(
                offset_of!(zext_delete_options_t, targets_mode),
                size_of::<usize>() + 16 + 3 * word + set + fallback
            );
            fallback + 8
        };
        assert_eq!(
            size_of::<zext_put_options_t>(),
            32 + 3 * word + (8 - word) + set + fallback
        );
        #[cfg(any(feature = "publication-options", feature = "publish-retry"))]
        {
            let at = size_of::<usize>();
            assert_eq!(offset_of!(zext_delete_options_t, qos), at);
            assert_eq!(offset_of!(zext_delete_options_t, retry), at + 8);
            assert_eq!(offset_of!(zext_delete_options_t, destination), at + 16);
            assert_eq!(
                size_of::<zext_publisher_put_options_t>(),
                at + 16 + 3 * word + set + fallback
            );
            // A delete's own set of links lies past a publisher's write's members.
            #[cfg(feature = "publication-reached-targets")]
            {
                assert_eq!(
                    offset_of!(zext_delete_options_t, links),
                    size_of::<zext_publisher_put_options_t>()
                );
                assert_eq!(
                    size_of::<zext_delete_options_t>(),
                    size_of::<zext_publisher_put_options_t>() + 8
                );
            }
            #[cfg(feature = "publication-fallback")]
            assert_eq!(
                offset_of!(zext_delete_options_t, link_report),
                at + 16 + 3 * word + set + 8
            );
            #[cfg(feature = "publication-targets")]
            assert_eq!(
                offset_of!(zext_delete_options_t, targets),
                at + 16 + 3 * word
            );
        }
    }
}

#[cfg(all(test, feature = "publication-options"))]
mod tests {
    use super::*;
    use wz_session_core::policy::{TargetedPublication, TargetedQuery};
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::reliability::Reliability;

    /// Put options of this build's size with `stated` and the QoS members set as given.
    fn stating(stated: u32, congestion: u8, priority: u8, reliability: u8) -> zext_put_options_t {
        zext_put_options_t {
            qos: zext_qos_t {
                stated,
                congestion_control: congestion,
                priority,
                reliability,
                is_express: 0,
            },
            ..zext_put_options_t::default()
        }
    }

    /// What reading `options` answers once admitted on a session of `policy`.
    fn answer<T: WriteOptions>(options: &T, policy: Option<&SessionPolicy>) -> ZResult {
        // SAFETY: a live struct of its size, holding no pointer but those the caller set.
        let stated = unsafe { WriteStatements::of(core::ptr::from_ref(options)) };
        stated
            .admitted(false, policy)
            .map_or_else(|code| code, |()| Z_OK)
    }

    /// A bit of `stated` this library has no member for is `ZEXT_ERR_UNSUPPORTED`, and a
    /// stated value zenoh-pico's enum does not name `Z_EINVAL`; a member not stated is not read,
    /// whatever it holds. Turned red by a reader that takes an unknown bit or clamps a value.
    #[test]
    fn a_qos_member_is_refused_by_what_it_states() {
        let policy = Some(SessionPolicy::defaults());
        let policy = policy.as_ref();
        assert_eq!(
            answer(&stating(1 << 4, 0, 0, 0), policy),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(
            answer(&stating(ZEXT_QOS_CONGESTION_CONTROL, 2, 0, 0), policy),
            Z_EINVAL
        );
        for priority in [0, 8] {
            assert_eq!(
                answer(&stating(ZEXT_QOS_PRIORITY, 0, priority, 0), policy),
                Z_EINVAL
            );
        }
        assert_eq!(
            answer(&stating(ZEXT_QOS_RELIABILITY, 0, 0, 2), policy),
            Z_EINVAL
        );
        assert_eq!(
            answer(&stating(0, 9, 9, 9), policy),
            Z_OK,
            "nothing stated, nothing read"
        );
        assert_eq!(
            answer(&stating(QOS_KNOWN, 1, 7, 1), policy),
            Z_OK,
            "every member at a value its enum names"
        );
    }

    /// A write's fallback falls back from the one node it is addressed to: the groups' fallback
    /// with a destination is read and laid on the write, and so is no fallback; the groups'
    /// fallback with no destination, or a reserved byte past the set, is `ZEXT_ERR_UNSUPPORTED`, and
    /// a value that names no fallback `Z_EINVAL`, with a destination and without. A report of the sends is read, lent to the write
    /// and counts nothing; one the door cannot fill is the code its read
    /// answered, the CONTROL its counts untouched. Turned red by a fallback taken with no node, an
    /// unknown value read as none, a report not laid on the write, or counts the program left
    /// taken for the write's.
    #[cfg(feature = "publication-fallback")]
    #[test]
    fn a_writes_fallback_is_read_only_with_its_node_and_its_report_is_lent_for_the_call() {
        use crate::link_report::zext_link_report_t;
        let node = z_id_t {
            id: [0xc7, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let mut on = SessionPolicy::defaults();
        let admits = on
            .select_targeted_publication(TargetedPublication::On)
            .is_ok();
        let policy = Some(&on);
        let falling = |fallback: u8, destination: *const z_id_t| zext_put_options_t {
            destination,
            fallback,
            ..zext_put_options_t::default()
        };
        let read = |options: &zext_put_options_t| {
            // SAFETY: a live struct of its size whose pointers are null or live.
            unsafe { WriteStatements::of(core::ptr::from_ref(options)) }
        };
        // A destination is admitted by the session's policy, which a build may hold off.
        if admits {
            assert_eq!(
                answer(&falling(ZEXT_WRITE_FALLBACK_GROUP, &node), policy),
                Z_OK
            );
        }
        let groups = read(&falling(ZEXT_WRITE_FALLBACK_GROUP, &node));
        assert!(groups.falls_back());
        let mut opts = PublishOptions::default();
        groups.apply(&mut opts);
        assert_eq!(opts.node_fallback(), NodeFallback::Groups);
        let none = read(&falling(ZEXT_WRITE_FALLBACK_NONE, &node));
        assert!(!none.falls_back(), "CONTROL: a node and no fallback");
        assert_eq!(
            answer(
                &falling(ZEXT_WRITE_FALLBACK_GROUP, core::ptr::null()),
                policy
            ),
            ZEXT_ERR_UNSUPPORTED,
            "a fallback with no node to fall back from"
        );
        for destination in [core::ptr::null(), core::ptr::from_ref(&node)] {
            assert_eq!(
                answer(&falling(ZEXT_WRITE_FALLBACK_GROUP + 1, destination), policy),
                Z_EINVAL,
                "a value that names no fallback"
            );
        }
        let reserved = zext_put_options_t {
            reserved_fallback: [0, 1, 0, 0, 0, 0],
            ..falling(ZEXT_WRITE_FALLBACK_NONE, &node)
        };
        assert_eq!(answer(&reserved, policy), ZEXT_ERR_UNSUPPORTED);

        let mut report = zext_link_report_t {
            struct_size: core::mem::size_of::<zext_link_report_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            entries: core::ptr::null_mut(),
            capacity: 1,
            count: 7,
            past_capacity: 7,
            group_entries: 0,
            reserved_group_entries: [0; 7],
        };
        let unfilled = zext_put_options_t {
            link_report: &mut report,
            ..zext_put_options_t::default()
        };
        assert_eq!(answer(&unfilled, policy), Z_EINVAL, "a report of no array");
        assert_eq!((report.count, report.past_capacity), (7, 7));
        report.capacity = 0;
        let reporting = zext_put_options_t {
            link_report: &mut report,
            ..zext_put_options_t::default()
        };
        let stated = read(&reporting);
        assert!(
            stated.goes_by_plan() && stated.asks().is_some_and(|asks| asks.states_link_report()),
            "a report is asked of the plan's faces"
        );
        let mut opts = PublishOptions::default();
        stated.apply(&mut opts);
        assert!(opts.states_link_report());
        assert_eq!(stated.finish(Z_OK), Z_OK);
        assert_eq!((report.count, report.past_capacity), (0, 0));
    }

    /// A put to a node the library chose itself is made while the session's `targeted-publication`
    /// is off, which says what a program may name; the CONTROL, the same node of the program's, is
    /// refused. With no node it is `ZEXT_ERR_UNSUPPORTED`, and a value that names no chooser
    /// `Z_EINVAL`. Turned red by the policy asked of the library's choice, or by the choice read
    /// with no node.
    #[cfg(feature = "publication-fallback")]
    #[test]
    fn a_node_the_library_chose_is_put_to_whatever_the_policy_says() {
        let node = z_id_t {
            id: [0xc7, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let mut off = SessionPolicy::defaults();
        // A build that holds the policy on refuses the statement, and then admits the CONTROL.
        let refuses = off
            .select_targeted_publication(TargetedPublication::Off)
            .is_ok();
        let policy = Some(&off);
        let chosen = |destination_by: u8, destination: *const z_id_t| zext_put_options_t {
            destination,
            destination_by,
            ..zext_put_options_t::default()
        };
        if refuses {
            let named = chosen(ZEXT_DESTINATION_BY_PROGRAM, &node);
            assert_eq!(answer(&named, policy), ZEXT_ERR_POLICY_OFF, "CONTROL");
        }
        assert_eq!(
            answer(&chosen(ZEXT_DESTINATION_BY_LIBRARY, &node), policy),
            Z_OK
        );
        let nobody = chosen(ZEXT_DESTINATION_BY_LIBRARY, core::ptr::null());
        assert_eq!(answer(&nobody, policy), ZEXT_ERR_UNSUPPORTED);
        let unnamed = ZEXT_DESTINATION_BY_LIBRARY + 1;
        for destination in [core::ptr::null(), core::ptr::from_ref(&node)] {
            assert_eq!(answer(&chosen(unnamed, destination), policy), Z_EINVAL);
        }
    }

    /// Put options naming `count` ids at `at`, nothing else stated.
    #[cfg(feature = "publication-targets")]
    fn addressed_to(at: *const z_id_t, count: usize) -> zext_put_options_t {
        zext_put_options_t {
            targets: at,
            target_count: count,
            ..zext_put_options_t::default()
        }
    }

    /// A set of nodes is read as a set: none for a null array and no count, `Z_ERR_NULL` for a
    /// count over a null array, `Z_EINVAL` for an array of no id, an all-zero id, an id that
    /// repeats an earlier one, or a set beside a destination; a set read is laid on the write as
    /// itself, its ids in their order, and names no single node. Turned red by a reader that folds
    /// a repeated id, takes an all-zero one, or lays a set read in part.
    #[cfg(feature = "publication-targets")]
    #[test]
    fn a_set_of_nodes_is_read_and_checked_as_a_set() {
        let node = |first: u8| z_id_t {
            id: [first, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let set = [node(0xa1), node(0xb2)];
        let repeated = [node(0xa1), node(0xb2), node(0xa1)];
        let zero = [node(0xa1), z_id_t { id: [0; 16] }];
        let read = |options: &zext_put_options_t| {
            // SAFETY: a live struct of its size whose set is null or live ids of its count.
            unsafe { WriteStatements::of(core::ptr::from_ref(options)) }
        };
        let policy = Some(SessionPolicy::defaults());
        let policy = policy.as_ref();
        assert_eq!(answer(&addressed_to(core::ptr::null(), 0), policy), Z_OK);
        let unaddressed = read(&addressed_to(core::ptr::null(), 0));
        assert!(unaddressed.goes_by_plan());
        assert_eq!(
            answer(&addressed_to(core::ptr::null(), 2), policy),
            Z_ERR_NULL
        );
        assert_eq!(answer(&addressed_to(set.as_ptr(), 0), policy), Z_EINVAL);
        assert_eq!(
            answer(&addressed_to(repeated.as_ptr(), repeated.len()), policy),
            Z_EINVAL,
            "a repeated id is the program's mistake, not folded"
        );
        assert_eq!(
            answer(&addressed_to(zero.as_ptr(), zero.len()), policy),
            Z_EINVAL
        );
        assert_eq!(
            answer(&addressed_to(set.as_ptr(), usize::MAX), policy),
            Z_EINVAL,
            "a count past what memory holds"
        );
        let one = node(0xc7);
        let both = zext_put_options_t {
            destination: &one,
            ..addressed_to(set.as_ptr(), set.len())
        };
        assert_eq!(
            answer(&both, policy),
            Z_EINVAL,
            "one node and a set of them"
        );

        let stated = read(&addressed_to(set.as_ptr(), set.len()));
        assert!(!stated.goes_by_plan());
        assert_eq!(stated.admitted(false, policy), Ok(()));
        let mut opts = PublishOptions::default();
        stated.apply(&mut opts);
        let laid = opts.target_nodes().expect("the write carries the set");
        assert_eq!(laid.nodes().len(), 2);
        assert!(laid.names(&[0xa1, 0xd1]) && laid.names(&[0xb2, 0xd1]));
        assert!(!laid.names(&[0xc7, 0xd1]));
        assert_eq!(opts.target_peer(), None, "a set names no single node");
    }

    /// A list sent to the nodes reached alone may be empty, lie nowhere and name a node twice, and is
    /// laid on the write as such with a report of its sends whether or not the program handed one; a
    /// count over a null array is `Z_ERR_NULL`, an all-zero id, a list beside a destination or a
    /// value that names no mode `Z_EINVAL`, and a reserved byte `ZEXT_ERR_UNSUPPORTED`. The CONTROL is the same repeated ids as a set, refused. Turned red by a
    /// list read as a set, by an empty one read as no set, which goes to every node, or by a set
    /// read as a list.
    #[cfg(feature = "publication-reached-targets")]
    #[test]
    fn a_list_of_nodes_is_read_whatever_it_repeats_or_lacks() {
        let node = |first: u8| z_id_t {
            id: [first, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let listed = |at: *const z_id_t, count: usize| zext_put_options_t {
            targets_mode: ZEXT_TARGETS_REACHED,
            ..addressed_to(at, count)
        };
        let policy = Some(SessionPolicy::defaults());
        let policy = policy.as_ref();
        let laid = |options: &zext_put_options_t| {
            // SAFETY: a live struct of its size whose list is null or live ids of its count.
            let stated = unsafe { WriteStatements::of(core::ptr::from_ref(options)) };
            assert!(stated.goes_by_plan());
            let asks = stated.asks().expect("a list is asked of the plan's faces");
            assert!(asks.states_link_report(), "its sends are counted");
            let asked = asks.nodes().map(|nodes| nodes.nodes().len());
            let mut opts = PublishOptions::default();
            stated.apply(&mut opts);
            assert!(opts.states_link_report(), "its sends are counted");
            let nodes = opts.target_nodes().expect("the write carries the list");
            assert!(!nodes.all_or_none());
            assert_eq!(asked, Some(nodes.nodes().len()), "the one list either way");
            nodes.nodes().len()
        };
        let twice = [node(0xa1), node(0xa1)];
        assert_eq!(laid(&listed(twice.as_ptr(), twice.len())), 2);
        assert_eq!(laid(&listed(twice.as_ptr(), 0)), 0, "an empty list");
        assert_eq!(
            laid(&listed(core::ptr::null(), 0)),
            0,
            "one that lies nowhere"
        );
        assert_eq!(
            answer(&addressed_to(twice.as_ptr(), twice.len()), policy),
            Z_EINVAL,
            "CONTROL: the same ids as a set"
        );
        assert_eq!(answer(&listed(core::ptr::null(), 1), policy), Z_ERR_NULL);
        let zero = [node(0xa1), z_id_t { id: [0; 16] }];
        assert_eq!(answer(&listed(zero.as_ptr(), 2), policy), Z_EINVAL);
        let one = node(0xc7);
        let both = zext_put_options_t {
            destination: &one,
            ..listed(core::ptr::null(), 0)
        };
        assert_eq!(answer(&both, policy), Z_EINVAL, "one node and a list");
        let unknown = zext_put_options_t {
            targets_mode: ZEXT_TARGETS_REACHED + 1,
            ..addressed_to(twice.as_ptr(), 1)
        };
        assert_eq!(answer(&unknown, policy), Z_EINVAL);
        let reserved = zext_put_options_t {
            reserved_targets_mode: [0, 0, 0, 0, 0, 0, 1],
            ..listed(twice.as_ptr(), 1)
        };
        assert_eq!(answer(&reserved, policy), ZEXT_ERR_UNSUPPORTED);
    }

    /// A write reads no route where no link was there to take it, none noted or each gone before it
    /// took it, and no subscriber of the session's own did, whether or not it hands a report of its
    /// links beside its own; and one whose links had no room is dropped, though the engine answers it
    /// sent. The CONTROLS: a link that took it and the session's own subscriber. Turned red by such a
    /// write read as sent.
    #[cfg(feature = "publication-fallback")]
    #[test]
    fn a_write_no_link_was_there_for_reads_no_route() {
        use crate::link_report::{zext_link_outcome_t, zext_link_report_t};
        use wz_session_core::link_report::LinkOutcome;
        let outcome = |reported: bool, noted: &[LinkOutcome], sent: Result<usize, FanoutError>| {
            let mut entries =
                [const { core::mem::MaybeUninit::<zext_link_outcome_t>::uninit() }; 2];
            // SAFETY: a plain C struct whose zeroed form is a valid one of no entry.
            let mut links: zext_link_report_t = unsafe { core::mem::zeroed() };
            links.struct_size = core::mem::size_of::<zext_link_report_t>();
            links.entries = entries.as_mut_ptr().cast();
            links.capacity = entries.len();
            let mut report = zext_send_report_t {
                struct_size: core::mem::size_of::<zext_send_report_t>(),
                outcome: 0xee,
                reserved: [0; 7],
            };
            let options = zext_put_options_t {
                report: &mut report,
                link_report: match reported {
                    true => &mut links,
                    false => core::ptr::null_mut(),
                },
                ..zext_put_options_t::default()
            };
            // SAFETY: a live struct of its size, its reports live.
            let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
            let mut opts = PublishOptions::default();
            stated.apply(&mut opts);
            for link in noted {
                // Noted and settled, as the engine notes a write's links.
                let of = opts.link_report.expect("the report handed");
                let entry = of.note(None, None, LinkOutcome::Dropped);
                of.settle(entry.expect("an entry to settle"), *link);
            }
            stated.sent(&sent);
            assert_eq!(stated.finish(Z_OK), Z_OK);
            report.outcome
        };
        use LinkOutcome::{Dropped, NoRoute, Sent};
        for (other, missed) in [
            (Dropped, FanoutError::TookInPart),
            (LinkOutcome::Aborted, FanoutError::LostInPart),
        ] {
            assert_eq!(
                outcome(true, &[Sent, other], Err(missed)),
                ZEXT_SEND_PARTIAL,
                "{missed:?}: owed to each and taken by one"
            );
        }
        for reported in [true, false] {
            let outcome = |noted, sent| outcome(reported, noted, sent);
            assert_eq!(outcome(&[], Ok(0)), ZEXT_SEND_NO_ROUTE);
            assert_eq!(outcome(&[NoRoute], Ok(0)), ZEXT_SEND_NO_ROUTE);
            assert_eq!(outcome(&[NoRoute, Sent], Ok(0)), ZEXT_SEND_SENT);
            assert_eq!(outcome(&[Dropped], Ok(0)), ZEXT_SEND_DROPPED);
            assert_eq!(outcome(&[NoRoute, Dropped], Ok(0)), ZEXT_SEND_DROPPED);
            assert_eq!(outcome(&[], Ok(1)), ZEXT_SEND_SENT, "its own took it");
        }
    }

    /// A write to a list reads by what each of its links made of it: every link's send taken is
    /// sent, some partial whatever the engine answered, none dropped where it answered no failure and
    /// refused where it did, and one the session's own subscribers alone took partial; a list no
    /// node of which is reached is no route. The CONTROL is the same report of a write to no list,
    /// which reads by the engine's answer alone. Turned red by a link's failure that hides the links
    /// that took it, or by a partial send read as sent.
    #[cfg(feature = "publication-reached-targets")]
    #[test]
    fn a_write_to_a_list_reads_by_what_each_link_made_of_it() {
        use wz_session_core::link_report::LinkOutcome;
        type Sent = Result<usize, FanoutError>;
        let outcome = |mode: u8, links: &[LinkOutcome], sent: Sent| {
            let set = [z_id_t { id: [0xa1; 16] }];
            let mut report = zext_send_report_t {
                struct_size: core::mem::size_of::<zext_send_report_t>(),
                outcome: 0xee,
                reserved: [0; 7],
            };
            let options = zext_put_options_t {
                targets_mode: mode,
                report: &mut report,
                ..addressed_to(set.as_ptr(), set.len())
            };
            // SAFETY: a live struct of its size, its list and its report live.
            let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
            let mut opts = PublishOptions::default();
            stated.apply(&mut opts);
            // As the engine asks of a set's report, whose sends it notes nowhere.
            if mode == ZEXT_TARGETS_ALL_OR_NONE {
                assert!(
                    !opts.report_refused(false),
                    "a report no program handed refuses nothing"
                );
            }
            for link in links {
                // Noted dropped and settled, as the engine notes a write's links.
                if let Some(noted) = opts.link_report {
                    let entry = noted.note(None, None, LinkOutcome::Dropped);
                    noted.settle(entry.expect("an entry to settle"), *link);
                }
            }
            stated.sent(&sent);
            assert_eq!(stated.finish(Z_OK), Z_OK);
            report.outcome
        };
        let listed = |links: &[LinkOutcome], sent| outcome(ZEXT_TARGETS_REACHED, links, sent);
        use LinkOutcome::{Dropped, NoRoute, Sent as Took};
        let refused = LinkOutcome::Refused(wz_session_core::link_report::LinkRefusal::TooLarge);
        assert_eq!(listed(&[Took, Took], Ok(0)), ZEXT_SEND_SENT);
        assert_eq!(listed(&[Took, Dropped], Ok(0)), ZEXT_SEND_PARTIAL);
        assert_eq!(listed(&[NoRoute, Took], Ok(0)), ZEXT_SEND_PARTIAL);
        assert_eq!(
            listed(&[Took, refused], Err(FanoutError::ExceedsCapacity)),
            ZEXT_SEND_PARTIAL
        );
        assert_eq!(listed(&[Dropped, Dropped], Ok(0)), ZEXT_SEND_DROPPED);
        assert_eq!(
            listed(&[Dropped], Ok(1)),
            ZEXT_SEND_PARTIAL,
            "its own took it"
        );
        assert_eq!(listed(&[], Ok(1)), ZEXT_SEND_SENT, "its own alone");
        assert_eq!(
            listed(&[refused], Err(FanoutError::ExceedsCapacity)),
            ZEXT_SEND_REFUSED
        );
        let unreached = wz_capi_port::StatementNotHonoured::NodesUnreached;
        assert_eq!(
            listed(&[], Err(FanoutError::NotHonoured(unreached))),
            ZEXT_SEND_NO_ROUTE
        );
        assert_eq!(
            outcome(ZEXT_TARGETS_ALL_OR_NONE, &[], Ok(0)),
            ZEXT_SEND_SENT,
            "CONTROL: a set reads by the engine's answer"
        );
    }

    /// A set is admitted where the session, or the publisher, takes one, with whether the publisher
    /// was declared for one node asked of a refusal alone: `Z_EINVAL` where it was,
    /// `ZEXT_ERR_POLICY_OFF` where the policy is off; a write that states no set reads neither.
    /// Turned red by a set sent where none is taken, by a publisher's node read for a write that is
    /// sent, or by one refusal answered for the other.
    #[cfg(feature = "publication-targets")]
    #[test]
    fn a_set_of_nodes_is_admitted_by_the_policy_and_refused_on_an_addressed_publisher() {
        let set = [z_id_t {
            id: [0xa1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        }];
        let options = addressed_to(set.as_ptr(), set.len());
        // SAFETY: a live struct of its size whose set is one live id.
        let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
        assert_eq!(
            stated.targets_admitted(|| false, || false),
            Err(ZEXT_ERR_POLICY_OFF)
        );
        assert_eq!(stated.targets_admitted(|| false, || true), Err(Z_EINVAL));
        assert_eq!(
            stated.targets_admitted(
                || true,
                || unreachable!("no node read for one that is sent")
            ),
            Ok(())
        );
        let plain = zext_put_options_t::default();
        // SAFETY: a live struct of its size, every pointer null.
        let none = unsafe { WriteStatements::of(core::ptr::from_ref(&plain)) };
        assert_eq!(
            none.targets_admitted(
                || unreachable!("no set, no policy read"),
                || unreachable!("nor the publisher's node")
            ),
            Ok(())
        );
    }

    /// The default put options state no set, and a program built before the set's members, its
    /// struct ending where they begin, is read whole. Turned red by a base that holds the set.
    #[cfg(feature = "publication-targets")]
    #[test]
    fn a_struct_built_before_a_set_of_nodes_is_read_whole() {
        use core::mem::offset_of;
        assert_eq!(
            crate::struct_bases::zext_put_options_t,
            offset_of!(zext_put_options_t, targets)
        );
        assert_eq!(
            crate::struct_bases::zext_delete_options_t,
            offset_of!(zext_delete_options_t, targets)
        );
        assert_eq!(
            crate::struct_bases::zext_publisher_put_options_t,
            offset_of!(zext_publisher_put_options_t, targets)
        );
        assert_eq!(
            crate::struct_bases::zext_publisher_put_options_t,
            offset_of!(zext_publisher_delete_options_t, targets)
        );
        let set = [z_id_t { id: [0xa1; 16] }];
        let options = zext_put_options_t {
            struct_size: offset_of!(zext_put_options_t, targets),
            ..addressed_to(set.as_ptr(), set.len())
        };
        // SAFETY: a live struct, readable past the size it declares.
        let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
        assert!(stated.goes_by_plan(), "members past its size are not read");
    }

    /// The stated members are laid over the write's own, and the others are left as they were.
    /// Turned red by an overlay that writes a member not stated, or misses one that is.
    #[test]
    fn the_stated_qos_is_laid_over_the_writes_own() {
        let mut options = stating(
            ZEXT_QOS_PRIORITY | ZEXT_QOS_EXPRESS | ZEXT_QOS_RELIABILITY,
            0,
            2,
            1,
        );
        options.qos.is_express = 1;
        // SAFETY: a live struct of its size, every pointer null.
        let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
        assert!(stated.goes_by_plan() && stated.asks().is_none());
        let mut opts = PublishOptions::default();
        opts.set_congestion_control(CongestionControl::Block);
        opts.set_priority(Priority::from_wire(6));
        opts.reliability = Reliability::Reliable;
        stated.apply(&mut opts);
        let qos = opts.qos.expect("a QoS is stated");
        assert_eq!(qos.priority(), Priority::from_wire(2));
        assert!(qos.is_express());
        assert_eq!(
            qos.congestion(),
            CongestionControl::Block,
            "a member not stated keeps the write's own"
        );
        assert_eq!(opts.reliability, Reliability::BestEffort);
        assert_eq!(opts.target_peer, None);
        // The levels such a put of a publisher rides by, the publisher's own below them.
        let of_entity = crate::pubsub::QosLevels {
            congestion_control: CongestionControl::Block,
            priority: Priority::from_wire(6),
            is_express: false,
            reliability: Reliability::Reliable,
            destination: wz_session_core::locality::Locality::Remote,
        };
        assert_eq!(
            stated.own_levels(of_entity.to_bits()).get(),
            Some(crate::pubsub::QosLevels {
                priority: Priority::from_wire(2),
                is_express: true,
                reliability: Reliability::BestEffort,
                ..of_entity
            })
        );
        assert_eq!(
            WriteStatements::none()
                .own_levels(of_entity.to_bits())
                .get(),
            None,
            "a write that states none rides by its entity's"
        );
    }

    /// A destination names a node by its id without the trailing zero bytes; an all-zero id is
    /// `Z_EINVAL`; the session's `targeted-publication` policy admits it
    /// (`ZEXT_ERR_POLICY_OFF` while it is off, `targeted-query` on or not) and a publisher's
    /// write, which reads no session's policy, is refused it. Turned red by a destination admitted
    /// while the policy is off, one admitted by the query's policy, or one a publisher sends.
    #[test]
    fn a_destination_is_admitted_by_the_sessions_policy_alone() {
        let node = z_id_t {
            id: [0xc7, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let options = zext_put_options_t {
            destination: &node,
            ..zext_put_options_t::default()
        };
        let off = SessionPolicy::defaults();
        assert!(!off.targeted_publication(), "the policy is off by default");
        assert_eq!(answer(&options, Some(&off)), ZEXT_ERR_POLICY_OFF);
        assert_eq!(
            answer(&options, None),
            ZEXT_ERR_UNSUPPORTED,
            "a publisher's write"
        );
        let mut queries = SessionPolicy::defaults();
        if queries.select_targeted_query(TargetedQuery::On).is_ok() {
            assert_eq!(
                answer(&options, Some(&queries)),
                ZEXT_ERR_POLICY_OFF,
                "the query's policy admits no write"
            );
        }
        let mut on = SessionPolicy::defaults();
        if on
            .select_targeted_publication(TargetedPublication::On)
            .is_ok()
        {
            assert_eq!(answer(&options, Some(&on)), Z_OK);
        }
        // SAFETY: a live struct of its size whose destination is a live id.
        let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
        assert_eq!(stated.destination(), Some(&[0xc7, 0xd1][..]));
        let mut opts = PublishOptions::default();
        stated.apply(&mut opts);
        assert_eq!(
            opts.target_peer(),
            Some(&[0xc7, 0xd1][..]),
            "the write carries it"
        );

        let nobody = z_id_t { id: [0; 16] };
        let options = zext_put_options_t {
            destination: &nobody,
            ..zext_put_options_t::default()
        };
        assert_eq!(answer(&options, Some(&on)), Z_EINVAL);
    }

    /// The attachment is spent whenever the struct is read, a refused one included, and laid on
    /// the write; one stated beside an attachment the upstream options carry is `Z_EINVAL`. A
    /// struct short of its base is not read, and its attachment stays the program's. Turned red by
    /// an attachment a refusal leaves unspent, or two taken for one write.
    #[test]
    fn the_attachment_is_spent_whenever_the_struct_is_read() {
        let owned = || {
            // SAFETY: an owned slot of zero bytes is the null one.
            let mut bytes: crate::abi::z_owned_bytes_t = unsafe { core::mem::zeroed() };
            // SAFETY: a fresh owned slot and a NUL-terminated text.
            let code = unsafe { crate::bytes::z_bytes_copy_from_str(&mut bytes, c"att".as_ptr()) };
            assert_eq!(code, Z_OK);
            bytes
        };
        let mut refused = owned();
        let options = zext_put_options_t {
            // SAFETY: the owned bytes live through the read.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut refused) },
            ..stating(1 << 4, 0, 0, 0)
        };
        assert_eq!(answer(&options, None), ZEXT_ERR_UNSUPPORTED);
        assert!(
            refused.handle.is_null(),
            "a refused write spent its attachment"
        );

        let mut kept = owned();
        let options = zext_put_options_t {
            // SAFETY: as above.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut kept) },
            ..zext_put_options_t::default()
        };
        // SAFETY: a live struct of its size whose attachment is a live moved payload.
        let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
        assert!(kept.handle.is_null(), "taken as the struct is read");
        assert!(stated.goes_by_plan(), "an attachment is the write's body");
        assert_eq!(stated.attachment(), Some(&b"att"[..]));
        let mut opts = PublishOptions::default();
        assert_eq!(stated.admitted(false, None), Ok(()));
        stated.apply(&mut opts);
        assert_eq!(opts.attachment, Some(&b"att"[..]));
        assert_eq!(
            stated.admitted(true, None),
            Err(Z_EINVAL),
            "two attachments for one write"
        );

        let mut short = owned();
        let options = zext_put_options_t {
            struct_size: core::mem::size_of::<usize>(),
            // SAFETY: as above.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut short) },
            ..zext_put_options_t::default()
        };
        assert_eq!(answer(&options, None), Z_EINVAL);
        assert!(
            !short.handle.is_null(),
            "a struct not read leaves its attachment"
        );
        // SAFETY: the program's own bytes, let go once.
        unsafe { crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut short)) };
    }

    /// The report is written last with what the body found of the write, or, for a write answered
    /// before the engine took it, sent for `Z_OK` and refused for any other code; a short report
    /// refuses the write with `Z_EINVAL` and is left as it was. Turned red by a report left
    /// unwritten on a refusal, or one written short of its size. A write answered sent though none of its
    /// links had room is dropped, whether or not a subscriber of the session's own was handed it.
    #[test]
    fn the_report_says_what_became_of_the_write() {
        #[cfg(feature = "publication-fallback")]
        use wz_session_core::link_report::LinkOutcome;
        let fresh = || zext_send_report_t {
            struct_size: core::mem::size_of::<zext_send_report_t>(),
            outcome: 0xA5,
            reserved: [0xA5; 7],
        };
        let read = |report: &mut zext_send_report_t| {
            let options = zext_put_options_t {
                report,
                ..zext_put_options_t::default()
            };
            // SAFETY: a live struct of its size whose report is a live struct of its size.
            unsafe { WriteStatements::of(core::ptr::from_ref(&options)) }
        };
        // The engine noted a link for each of `links` and settled those that say how, and answered the
        // write sent, `own` of the session's subscribers handed it.
        #[cfg(feature = "publication-fallback")]
        let links_made = |stated: &WriteStatements, links: &[Option<LinkOutcome>], own: usize| {
            let mut opts = PublishOptions::default();
            stated.apply(&mut opts);
            let noted = opts
                .link_report
                .expect("a write with a report counts its links");
            for link in links {
                let entry = noted.note(None, None, LinkOutcome::Dropped);
                if let Some(link) = link {
                    noted.settle(entry.expect("an entry to settle"), *link);
                }
            }
            stated.sent(&Ok(own));
        };
        // What the write does, what its door answers, and what the report then says.
        type Case<'a> = (&'a dyn Fn(&WriteStatements), ZResult, zext_send_outcome_t);
        let cases: &[Case<'_>] = &[
            (&|_| {}, Z_OK, ZEXT_SEND_SENT),
            (&|_| {}, Z_ERR_NULL, ZEXT_SEND_REFUSED),
            (&|stated| stated.held_back(), Z_OK, ZEXT_SEND_HELD_BACK),
            (&|stated| stated.no_route(), Z_OK, ZEXT_SEND_NO_ROUTE),
            (
                &|stated| stated.sent(&Err(FanoutError::HeldConduit)),
                Z_OK,
                ZEXT_SEND_DROPPED,
            ),
            #[cfg(feature = "publish-retry")]
            (
                &|stated| stated.sent(&Err(FanoutError::RetrySpent)),
                crate::result::ZEXT_ERR_BUSY,
                ZEXT_SEND_DROPPED,
            ),
            (&|stated| stated.sent(&Ok(1)), Z_OK, ZEXT_SEND_SENT),
            #[cfg(feature = "publication-fallback")]
            (&|stated| stated.sent(&Ok(0)), Z_OK, ZEXT_SEND_NO_ROUTE),
            #[cfg(not(feature = "publication-fallback"))]
            (&|stated| stated.sent(&Ok(0)), Z_OK, ZEXT_SEND_SENT),
            #[cfg(feature = "publication-fallback")]
            (
                &|stated| links_made(stated, &[None], 0),
                Z_OK,
                ZEXT_SEND_DROPPED,
            ),
            #[cfg(feature = "publication-fallback")]
            (
                &|stated| links_made(stated, &[None], 1),
                Z_OK,
                ZEXT_SEND_DROPPED,
            ),
            #[cfg(feature = "publication-fallback")]
            (
                &|stated| links_made(stated, &[None, Some(LinkOutcome::Sent)], 0),
                Z_OK,
                ZEXT_SEND_SENT,
            ),
        ];
        for &(body, code, outcome) in cases {
            let mut report = fresh();
            let stated = read(&mut report);
            body(&stated);
            assert_eq!(stated.finish(code), code, "the code is handed back");
            assert_eq!(
                report,
                zext_send_report_t {
                    struct_size: core::mem::size_of::<zext_send_report_t>(),
                    outcome,
                    reserved: [0; 7],
                }
            );
        }
        crate::sized::a_short_struct_is_refused_untouched::<zext_send_report_t, _>(
            |at| {
                let options = zext_put_options_t {
                    report: at,
                    ..zext_put_options_t::default()
                };
                // SAFETY: a live struct of its size; the report is the check's buffer.
                let stated = unsafe { WriteStatements::of(core::ptr::from_ref(&options)) };
                let code = stated
                    .admitted(false, None)
                    .map_or_else(|code| code, |()| Z_OK);
                stated.finish(code)
            },
            Z_EINVAL,
        );
    }

    /// What reading a publisher's declaration at `at` answers on a session of `policy`.
    fn declared(at: *const zext_publisher_options_t, policy: &SessionPolicy) -> ZResult {
        // SAFETY: the caller's: a struct of its `struct_size` readable bytes whose destination is
        // null or a live id.
        unsafe { crate::sized_in::read_in(at) }
            .and_then(|declaration| {
                // SAFETY: as above.
                unsafe { declared_node(declaration.destination, policy) }
            })
            .map_or_else(|code| code, |_| Z_OK)
    }

    /// A publisher's destination is the node its id names, without the trailing zero bytes; an
    /// all-zero id is `Z_EINVAL`; the session's `targeted-publication` policy admits it
    /// (`ZEXT_ERR_POLICY_OFF` while it is off, `targeted-query` on or not), and no destination
    /// is admitted whatever the policy. A null declaration is no node, and a destination stated on
    /// no session is `Z_ERR_NULL`. Turned red by a destination admitted while the policy is off,
    /// one admitted by the query's policy, or a node other than the one the id names.
    #[test]
    fn a_publishers_destination_is_admitted_by_targeted_publication() {
        let node = z_id_t {
            id: [0xc7, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let addressed = zext_publisher_options_t {
            destination: &node,
            ..zext_publisher_options_t::default()
        };
        let off = SessionPolicy::defaults();
        assert!(!off.targeted_publication());
        assert_eq!(declared(&addressed, &off), ZEXT_ERR_POLICY_OFF);
        assert_eq!(
            declared(&zext_publisher_options_t::default(), &off),
            Z_OK,
            "no destination needs no policy"
        );
        let mut queries = SessionPolicy::defaults();
        if queries.select_targeted_query(TargetedQuery::On).is_ok() {
            assert_eq!(declared(&addressed, &queries), ZEXT_ERR_POLICY_OFF);
        }
        let mut on = SessionPolicy::defaults();
        if on
            .select_targeted_publication(TargetedPublication::On)
            .is_ok()
        {
            // SAFETY: a live struct whose destination is a live id.
            let admitted = unsafe { declared_node(addressed.destination, &on) };
            assert_eq!(
                admitted,
                Ok(Some(SessionZid::new(&[0xc7, 0xd1]).expect("a zid")))
            );
            let nobody = z_id_t { id: [0; 16] };
            let nobody = zext_publisher_options_t {
                destination: &nobody,
                ..zext_publisher_options_t::default()
            };
            assert_eq!(declared(&nobody, &on), Z_EINVAL);
        }
        // SAFETY: null pointers are the cases under test; the declaration is a live struct.
        unsafe {
            assert_eq!(
                declared_on(core::ptr::null(), core::ptr::null()).1,
                DoorNode::NONE
            );
            assert_eq!(
                declared_on(core::ptr::null(), &addressed).1.admitted(),
                Err(Z_ERR_NULL),
                "a destination on no session"
            );
            assert_eq!(
                declared_on(core::ptr::null(), &zext_publisher_options_t::default())
                    .1
                    .admitted(),
                Ok(None)
            );
        }
    }

    /// A publisher's door refused for what it states (a struct shorter than its base here) is a
    /// row of the declaration body all the same: its kind takes the options' moved encoding before
    /// the refusal is answered, and its block is left null. Turned red by a door that answers its
    /// statement's refusal before its kind took what the options moved in, or that leaves the
    /// block as it was.
    #[test]
    fn a_publisher_refused_for_its_statement_takes_its_encoding_and_leaves_its_block_null() {
        const STALE: *mut core::ffi::c_void =
            core::ptr::without_provenance_mut::<core::ffi::c_void>(0xAA);
        let mut encoding = crate::encoding::z_owned_encoding_t::null_value();
        // SAFETY: a live encoding block and a NUL-terminated text.
        let made = unsafe {
            crate::encoding::z_encoding_from_str(&mut encoding, c"text/plain;s".as_ptr())
        };
        assert_eq!(made, Z_OK);
        assert!(!crate::encoding::spent(&encoding), "CONTROL: it holds one");
        // SAFETY: a zeroed options value the default writes over.
        let mut options: crate::pubsub::z_publisher_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live options value.
        unsafe { crate::pubsub::z_publisher_options_default(&mut options) };
        options.encoding = core::ptr::from_mut(&mut encoding).cast();
        let short = zext_publisher_options_t {
            struct_size: 1,
            ..zext_publisher_options_t::default()
        };
        let mut out = crate::pubsub::z_owned_publisher_t {
            handle: STALE,
            _pad: [STALE; 3],
        };
        // SAFETY: a null session and key; a live block, options and statement.
        let code = unsafe {
            zext_declare_publisher(
                core::ptr::null(),
                &mut out,
                core::ptr::null(),
                &options,
                &short,
            )
        };
        assert_eq!(code, Z_EINVAL, "the statement's refusal, not the session's");
        assert!(
            crate::encoding::spent(&encoding),
            "the moved encoding was taken"
        );
        assert!(out.handle.is_null() && out._pad.iter().all(|word| word.is_null()));
    }

    /// The declaring door refuses a null out-parameter. Turned red by a door that writes through
    /// it.
    #[test]
    fn a_publisher_declared_into_nothing_is_refused() {
        // SAFETY: the null out-parameter is the case under test.
        let code = unsafe {
            zext_declare_publisher(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            )
        };
        assert_eq!(code, Z_ERR_NULL);
    }
}

/// The doors over linked sessions: one that listens and those that dial it, opened from configs
/// that state each one's `targeted-publication`.
#[cfg(all(
    test,
    feature = "publication-options",
    feature = "peer",
    feature = "config-policy",
    feature = "config-limits",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod sessions {
    use core::ffi::{c_int, c_void, CStr};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
    use crate::config_policy::zext_config_set_policy;
    use crate::result::{ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL};
    use crate::sim_world::{Node, World};
    use crate::zid::z_info_zid;
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_publisher, z_declare_subscriber, z_loaned_sample_t, z_owned_closure_sample_t,
        z_owned_publisher_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_loan,
        z_publisher_move, z_publisher_put, z_put, z_put_options_default, z_put_options_t,
        z_sample_attachment, z_sample_keyexpr, z_sample_kind, z_sample_priority, z_session_loan,
        z_subscriber_drop, z_subscriber_move, zp_config_insert, Z_CONFIG_CONNECT_KEY,
        Z_CONFIG_LISTEN_KEY, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
    };

    /// One sample a subscriber heard: its key, kind, priority and attachment.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Heard {
        key: String,
        kind: crate::z_sample_kind_t,
        priority: c_int,
        attachment: Option<Vec<u8>>,
    }

    unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let heard = &*context.cast::<Mutex<Vec<Heard>>>();
        let key = crate::keyexpr::keyexpr_str(z_sample_keyexpr(sample)).unwrap_or_default();
        let attachment = crate::bytes::bytes_ref(z_sample_attachment(sample))
            .map(|bytes| bytes.as_slice().to_vec());
        heard.lock().expect("the list").push(Heard {
            key: key.to_owned(),
            kind: z_sample_kind(sample),
            priority: z_sample_priority(sample),
            attachment,
        });
    }

    /// A session of `world`, listening when `key` is `Z_CONFIG_LISTEN_KEY` and dialling the
    /// listener otherwise, its `targeted-publication` stated `targeted`, which the test build's
    /// domain holds both values of, with room for a subscriber and two publishers.
    fn open(world: &Arc<World>, key: u8, targeted: &'static CStr) -> Node {
        open_stating(world, key, targeted, &[])
    }

    /// [`open`]'s session with each policy of `also` stated too.
    fn open_stating(
        world: &Arc<World>,
        key: u8,
        targeted: &'static CStr,
        also: &'static [(&'static CStr, &'static CStr)],
    ) -> Node {
        world.configure_next_open(move |config| {
            // SAFETY: the config of the world's next open, loaned mutably.
            unsafe {
                assert_eq!(
                    zp_config_insert(
                        config,
                        crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                        c"MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=2,MAX_DECLARED_KEYEXPRS=8".as_ptr(),
                    ),
                    Z_OK
                );
                assert_eq!(
                    zext_config_set_policy(
                        config,
                        c"targeted-publication".as_ptr(),
                        targeted.as_ptr()
                    ),
                    Z_OK,
                    "the test build's domain of targeted-publication holds {targeted:?}"
                );
                for (policy, value) in also {
                    assert_eq!(
                        zext_config_set_policy(config, policy.as_ptr(), value.as_ptr()),
                        Z_OK,
                        "{policy:?} = {value:?}"
                    );
                }
            }
        });
        if key == Z_CONFIG_LISTEN_KEY {
            world.listening()
        } else {
            world.dialling()
        }
    }

    fn key(text: &'static str) -> z_loaned_keyexpr_t {
        z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
    }

    unsafe fn payload() -> z_owned_bytes_t {
        let mut bytes: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
        bytes
    }

    fn fresh_report() -> zext_send_report_t {
        zext_send_report_t {
            struct_size: core::mem::size_of::<zext_send_report_t>(),
            outcome: 0xA5,
            reserved: [0xA5; 7],
        }
    }

    /// Turn `world` until `publisher`, which nothing matches, holds back what it is given: its
    /// peers ended their answers, before which its filter lets every write go.
    ///
    /// # Safety
    /// `publisher` is a declared publisher of a session of `world`.
    unsafe fn until_held_back(world: &World, publisher: &z_owned_publisher_t) {
        // SAFETY: the caller's: the block's handle stands while the publisher does.
        let handle =
            unsafe { crate::write_filter::filtered_at(z_publisher_loan(publisher).cast()) }
                .expect("a declared publisher");
        let engine = handle.engine().expect("its session stands");
        world.turns_until("the peers to end their answers", || {
            engine.write_filter_holds_back(handle.entity().id())
        });
    }

    fn heard_on(heard: &Mutex<Vec<Heard>>, key: &str) -> Vec<Heard> {
        heard
            .lock()
            .expect("the list")
            .iter()
            .filter(|sample| sample.key == key)
            .cloned()
            .collect()
    }

    /// A publisher's put that brings no more than levels of its own is sent from its publisher's
    /// plan as the put with neither options nor statements is, heard with those levels, reported
    /// and its payload spent; the publisher's next is heard with the publisher's. So is one whose
    /// options are the defaults, or bring an attachment. One that states anything else, or states what is refused, is not:
    /// it goes the write family's way, whose answer it gets. Turned red by a door that sends one
    /// by its publisher's levels, that leaves its report unwritten, or that asks the plan for what
    /// it does not carry (`WriteStatements::goes_by_plan`).
    #[test]
    fn a_publishers_put_of_its_own_levels_is_sent_from_its_plan() {
        use crate::pubsub::send_rows::kept;
        let world = World::new();
        let heard = Mutex::new(Vec::<Heard>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let at = key("demo/pubopt/levels");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*dialler),
                    &mut publisher,
                    &at,
                    core::ptr::null()
                ),
                Z_OK
            );
            let loaned = z_publisher_loan(&publisher);
            let mut defaults = core::mem::zeroed::<crate::pubsub::z_publisher_put_options_t>();
            crate::pubsub::z_publisher_put_options_default(&mut defaults);
            // A put stating `stated` beside `options`: its answer, and how many went from a plan.
            let put = |options: *const crate::pubsub::z_publisher_put_options_t,
                       stated: *const zext_publisher_put_options_t| {
                let (mut bytes, before) = (payload(), kept());
                let code = zext_publisher_put(loaned, z_bytes_move(&mut bytes), options, stated);
                assert!(bytes.handle.is_null(), "its payload spent");
                (code, kept() - before)
            };
            let bare = || put(core::ptr::null(), core::ptr::null());
            world.turns_until("a put from its plan", || bare() == (Z_OK, 1));
            world.turns_to_rest();
            let before = heard_on(&heard, "demo/pubopt/levels").len();

            let own = zext_qos_t {
                stated: ZEXT_QOS_PRIORITY | ZEXT_QOS_EXPRESS,
                priority: 2,
                is_express: 1,
                ..zext_qos_t::default()
            };
            let mut report = fresh_report();
            let levels = zext_publisher_put_options_t {
                qos: own,
                report: &mut report,
                ..zext_publisher_put_options_t::default()
            };
            // The row the write family's body was last handed: the delete's, until it is asked.
            assert_eq!(
                zext_publisher_delete(core::ptr::null(), core::ptr::null(), core::ptr::null()),
                Z_ERR_NULL
            );
            let family = crate::pubsub::send_rows::handed();
            assert_eq!(put(core::ptr::null(), &levels), (Z_OK, 1), "from the plan");
            assert_eq!(report.outcome, ZEXT_SEND_SENT);
            assert_eq!(crate::pubsub::send_rows::handed(), family, "by its door");
            assert_eq!(bare(), (Z_OK, 1), "the publisher's own");
            assert_eq!(put(&defaults, &levels), (Z_OK, 1), "beside the defaults");
            assert_eq!(
                put(&defaults, core::ptr::null()),
                (Z_OK, 1),
                "the defaults alone"
            );
            assert_eq!(crate::pubsub::send_rows::handed(), family, "by its door");
            let mut moved = payload();
            let mut brings = defaults;
            brings.attachment = z_bytes_move(&mut moved);
            assert_eq!(put(&brings, &levels), (Z_OK, 1), "beside an attachment");
            assert!(moved.handle.is_null(), "its attachment spent");
            assert_ne!(
                crate::pubsub::send_rows::handed(),
                family,
                "CONTROL: the family's"
            );

            let unnamed = zext_publisher_put_options_t {
                qos: zext_qos_t {
                    stated: 1 << 4,
                    ..zext_qos_t::default()
                },
                ..zext_publisher_put_options_t::default()
            };
            assert_eq!(put(core::ptr::null(), &unnamed), (ZEXT_ERR_UNSUPPORTED, 0));
            let node = z_info_zid(z_session_loan(&*listener));
            let addressed = zext_publisher_put_options_t {
                destination: &node,
                ..zext_publisher_put_options_t::default()
            };
            assert_eq!(
                put(core::ptr::null(), &addressed),
                (ZEXT_ERR_UNSUPPORTED, 0)
            );
            #[cfg(feature = "publish-retry")]
            {
                let retried = zext_publisher_put_options_t {
                    retry: zext_retry_t {
                        attempts: 2,
                        delay_us: 5,
                    },
                    ..zext_publisher_put_options_t::default()
                };
                assert_eq!(put(core::ptr::null(), &retried), (ZEXT_ERR_POLICY_OFF, 0));
            }
            let mut attachment = payload();
            let attached = zext_publisher_put_options_t {
                qos: own,
                attachment: z_bytes_move(&mut attachment),
                ..zext_publisher_put_options_t::default()
            };
            assert_eq!(
                put(core::ptr::null(), &attached),
                (Z_OK, 1),
                "an attachment, which is the write's body"
            );

            world.turns_until("the puts sent", || {
                heard_on(&heard, "demo/pubopt/levels").len() == before + 6
            });
            let sent: Vec<(c_int, bool)> = heard_on(&heard, "demo/pubopt/levels")[before..]
                .iter()
                .map(|sample| {
                    (
                        sample.priority,
                        sample.attachment.iter().any(|bytes| !bytes.is_empty()),
                    )
                })
                .collect();
            assert_eq!(
                sent,
                [
                    (2, false),
                    (5, false),
                    (2, false),
                    (5, false),
                    (2, true),
                    (2, true)
                ]
            );
            z_publisher_drop(z_publisher_move(&mut publisher));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A publisher whose declared encoding has a schema reads that schema from its filter's row once
    /// for each put it sends: the first, which no plan stands for, those a take sends until one
    /// does, and those its plan sends. One its filter holds back reads none: it is put before any
    /// subscriber stands, its peer's answer ended. Turned red by a put that is filled for a plan none is kept of, and filled
    /// again by the family.
    // Of a build that counts the reads (`row_reads`).
    #[cfg(feature = "link-tcp")]
    #[test]
    fn a_declared_schema_is_read_once_for_each_put() {
        use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
        use crate::write_filter::row_reads;
        let world = World::new();
        let heard = Mutex::new(Vec::<Heard>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
            let at = key("demo/pubopt/schema");
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
            let mut encoding = z_owned_encoding_t::null_value();
            assert_eq!(
                z_encoding_from_str(&mut encoding, c"text/plain;s".as_ptr()),
                Z_OK
            );
            let mut options = core::mem::zeroed::<crate::pubsub::z_publisher_options_t>();
            crate::pubsub::z_publisher_options_default(&mut options);
            options.encoding = z_encoding_move(&mut encoding).cast();
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(z_session_loan(&*dialler), &mut publisher, &at, &options),
                Z_OK
            );
            let loaned = z_publisher_loan(&publisher);
            // A bare put: its answer, how many went from a plan and how many reads it made.
            let put = || {
                let (mut bytes, kept, reads) =
                    (payload(), crate::pubsub::send_rows::kept(), row_reads());
                let code = z_publisher_put(loaned, z_bytes_move(&mut bytes), core::ptr::null());
                (
                    code,
                    crate::pubsub::send_rows::kept() - kept,
                    row_reads() - reads,
                )
            };
            until_held_back(&world, &publisher);
            assert_eq!(put(), (Z_OK, 0, 0), "held back, nothing stands to match");
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let mut taken = 0;
            world.turns_until("a put from its plan", || match put() {
                (Z_OK, 1, 1) => true,
                (Z_OK, 0, 0) => false,
                (Z_OK, 0, 1) => {
                    taken += 1;
                    false
                }
                other => panic!("a put answered {other:?}"),
            });
            assert!(
                taken > 0,
                "CONTROL: a put sent by a take, which keeps the plan"
            );
            assert_eq!(put(), (Z_OK, 1, 1), "and by the plan again");
            world.turns_until("the puts heard", || {
                heard_on(&heard, "demo/pubopt/schema").len() == taken + 2
            });
            z_publisher_drop(z_publisher_move(&mut publisher));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A session that dialled a listening one writes through the four doors: a delete carries the
    /// attachment its statements gave it, a put and a publisher's put are heard with the priority
    /// stated for them while the next plain write is heard with its own, a put addressed to the
    /// listener reaches it and one addressed to a node no link reaches reports
    /// `ZEXT_SEND_NO_ROUTE` and reaches nobody, a publisher's write is refused a destination, and
    /// a publisher's write its filter holds back, nothing matching it, reports
    /// `ZEXT_SEND_HELD_BACK` where `z_publisher_put` answers `Z_OK` alike.
    /// The CONTROL for the write that reaches nobody is a plain put made after it on the one link,
    /// heard while it is not. Turned red by a door that drops what it states, or sends a write
    /// addressed to no one.
    #[test]
    fn a_write_is_sent_as_its_statements_say() {
        let world = World::new();
        let heard = Mutex::new(Vec::<Heard>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let all = key("demo/pubopt/**");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &all,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
            let zs = z_session_loan(&*dialler);
            let ready = key("demo/pubopt/ready");
            world.turns_until("the link", || {
                let mut bytes = payload();
                z_put(zs, &ready, z_bytes_move(&mut bytes), core::ptr::null());
                !heard_on(&heard, "demo/pubopt/ready").is_empty()
            });

            // A delete's attachment.
            let mut attachment = payload();
            let mut report = fresh_report();
            let deleted = key("demo/pubopt/deleted");
            let stated = zext_delete_options_t {
                attachment: z_bytes_move(&mut attachment),
                report: &mut report,
                ..zext_delete_options_t::default()
            };
            assert_eq!(zext_delete(zs, &deleted, core::ptr::null(), &stated), Z_OK);
            assert_eq!(report.outcome, ZEXT_SEND_SENT);
            world.turns_until("the delete", || {
                !heard_on(&heard, "demo/pubopt/deleted").is_empty()
            });
            let delete = &heard_on(&heard, "demo/pubopt/deleted")[0];
            assert_eq!(delete.kind, Z_SAMPLE_KIND_DELETE);
            assert_eq!(delete.attachment.as_deref(), Some(&b"x"[..]));

            // A put's own priority, and the next plain put's.
            let priority = key("demo/pubopt/priority");
            let stated = zext_put_options_t {
                qos: zext_qos_t {
                    stated: ZEXT_QOS_PRIORITY,
                    priority: 2,
                    ..zext_qos_t::default()
                },
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &priority,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &priority, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            world.turns_until("both puts", || {
                heard_on(&heard, "demo/pubopt/priority").len() == 2
            });
            let both: Vec<c_int> = heard_on(&heard, "demo/pubopt/priority")
                .iter()
                .map(|sample| sample.priority)
                .collect();
            assert_eq!(both, [2, 5], "the stated priority, then the put's own");
            assert!(heard_on(&heard, "demo/pubopt/priority")
                .iter()
                .all(|sample| sample.kind == Z_SAMPLE_KIND_PUT));

            // A publisher's write with a priority of its own, then its declared one.
            let published = key("demo/pubopt/publisher");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &published, core::ptr::null()),
                Z_OK
            );
            let stated = zext_publisher_put_options_t {
                qos: zext_qos_t {
                    stated: ZEXT_QOS_PRIORITY,
                    priority: 3,
                    ..zext_qos_t::default()
                },
                ..zext_publisher_put_options_t::default()
            };
            world.turns_until("the publisher's stated put", || {
                let mut bytes = payload();
                let code = zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                assert_eq!(code, Z_OK);
                !heard_on(&heard, "demo/pubopt/publisher").is_empty()
            });
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK
            );
            world.turns_until("the publisher's plain put", || {
                heard_on(&heard, "demo/pubopt/publisher")
                    .iter()
                    .any(|sample| sample.priority == 5)
            });
            assert!(heard_on(&heard, "demo/pubopt/publisher")
                .iter()
                .all(|sample| sample.priority == 3 || sample.priority == 5));
            assert_eq!(heard_on(&heard, "demo/pubopt/publisher")[0].priority, 3);
            let listener_id = z_info_zid(z_session_loan(&*listener));
            let mut report = fresh_report();
            let stated = zext_publisher_put_options_t {
                destination: &listener_id,
                report: &mut report,
                ..zext_publisher_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                ZEXT_ERR_UNSUPPORTED,
                "a publisher's write names no node"
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);
            assert!(bytes.handle.is_null(), "its payload spent");
            z_publisher_drop(z_publisher_move(&mut publisher));

            // A publisher nothing matches: its write is held back, which only the report tells.
            let lonely = key("demo/held/lonely");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &lonely, core::ptr::null()),
                Z_OK
            );
            until_held_back(&world, &publisher);
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK,
                "the upstream twin answers Z_OK"
            );
            let mut report = fresh_report();
            let stated = zext_publisher_put_options_t {
                report: &mut report,
                ..zext_publisher_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            assert_eq!(report.outcome, ZEXT_SEND_HELD_BACK);
            z_publisher_drop(z_publisher_move(&mut publisher));

            // A put addressed to the listener, and one addressed to nobody.
            let addressed = key("demo/pubopt/addressed");
            let mut report = fresh_report();
            let stated = zext_put_options_t {
                destination: &listener_id,
                report: &mut report,
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &addressed,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            assert_eq!(report.outcome, ZEXT_SEND_SENT);
            world.turns_until("the addressed put", || {
                !heard_on(&heard, "demo/pubopt/addressed").is_empty()
            });
            let nobody = crate::zid::z_id_t { id: [0xee; 16] };
            let nowhere = key("demo/pubopt/nowhere");
            let mut report = fresh_report();
            let stated = zext_put_options_t {
                destination: &nobody,
                report: &mut report,
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &nowhere,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            assert_eq!(report.outcome, ZEXT_SEND_NO_ROUTE);
            assert!(bytes.handle.is_null(), "its payload spent");
            let after = key("demo/pubopt/after");
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &after, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            world.turns_until("the CONTROL", || {
                !heard_on(&heard, "demo/pubopt/after").is_empty()
            });
            assert!(
                heard_on(&heard, "demo/pubopt/nowhere").is_empty(),
                "a write addressed to no linked node reached nobody"
            );

            // The listener's policy is off: it addresses no write, and spends what it was handed.
            let dialler_id = z_info_zid(zs);
            let mut report = fresh_report();
            let stated = zext_put_options_t {
                destination: &dialler_id,
                report: &mut report,
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    z_session_loan(&*listener),
                    &after,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                ZEXT_ERR_POLICY_OFF
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);
            assert!(bytes.handle.is_null(), "its payload spent");

            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A put that carries an attachment in its options and in its statements is `Z_EINVAL`, both
    /// spent and nothing sent; a short report refuses the write and is left as it was. Turned red by
    /// a door that sends a write with two attachments, or writes a report short of its size.
    #[test]
    fn a_write_refused_spends_what_it_moved_in() {
        let world = World::new();
        // SAFETY: as above.
        unsafe {
            let session = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
            let zs = z_session_loan(&*session);
            let lonely = key("demo/pubopt/lonely");
            let mut options: z_put_options_t = core::mem::zeroed();
            z_put_options_default(&mut options);
            let mut own = payload();
            options.attachment = z_bytes_move(&mut own);
            let mut extra = payload();
            let mut report = fresh_report();
            let stated = zext_put_options_t {
                attachment: z_bytes_move(&mut extra),
                report: &mut report,
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(zs, &lonely, z_bytes_move(&mut bytes), &options, &stated),
                Z_EINVAL
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);
            assert!(own.handle.is_null() && extra.handle.is_null() && bytes.handle.is_null());

            let mut short = zext_send_report_t {
                struct_size: 1,
                ..fresh_report()
            };
            let stated = zext_put_options_t {
                report: &mut short,
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &lonely,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_EINVAL
            );
            assert_eq!(
                (short.struct_size, short.outcome),
                (1, 0xA5),
                "left as it was"
            );
            assert!(bytes.handle.is_null(), "its payload spent");
            world.end([session]);
        }
    }

    /// Every refusal a write door documents sends nothing, over a peer that dialled a listening
    /// session: the session's writes, its publisher's, its querier's gets and the listener's
    /// replies to a query it kept.
    #[cfg(all(feature = "query", feature = "queryable"))]
    mod silent {
        use core::sync::atomic::{AtomicUsize, Ordering};

        use super::*;
        use crate::pubsub::{
            z_delete, z_publisher_delete, z_publisher_put_options_default,
            z_publisher_put_options_t,
        };
        use crate::result::{Z_ERR_KEYEXPR_NOT_MATCH, Z_ERR_NULL, Z_ERR_SESSION_CLOSED};
        use crate::{
            z_closure_query, z_closure_query_move, z_closure_reply, z_closure_reply_move,
            z_declare_querier, z_declare_queryable, z_loaned_query_t, z_loaned_reply_t,
            z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_querier_t, z_owned_query_t,
            z_owned_queryable_t, z_querier_drop, z_querier_get, z_querier_get_matching_status,
            z_querier_loan, z_querier_move, z_querier_options_default, z_querier_options_t,
            z_query_clone, z_query_drop, z_query_loan, z_query_move, z_query_reply,
            z_query_reply_del, z_query_reply_err, z_queryable_drop, z_queryable_move,
        };

        /// What reached the listening session or came back from it: the samples its subscriber
        /// heard, the queries its queryable was handed, the first of them kept, and the replies
        /// the dialler's gets heard.
        #[derive(Default)]
        struct Seen {
            samples: Mutex<Vec<Heard>>,
            queries: AtomicUsize,
            kept: Mutex<Option<z_owned_query_t>>,
            replies: AtomicUsize,
        }

        impl Seen {
            /// Everything that reached either end, as one count.
            fn count(&self) -> usize {
                self.samples.lock().expect("the list").len()
                    + self.queries.load(Ordering::SeqCst)
                    + self.replies.load(Ordering::SeqCst)
            }
        }

        /// The queryable's callback: each query counted, the first kept unanswered.
        unsafe extern "C" fn keep_first(query: *const z_loaned_query_t, context: *mut c_void) {
            let seen = &*context.cast::<Seen>();
            seen.queries.fetch_add(1, Ordering::SeqCst);
            let mut kept = seen.kept.lock().expect("the slot");
            if kept.is_none() {
                let mut copy: z_owned_query_t = core::mem::zeroed();
                if z_query_clone(&mut copy, query) == Z_OK {
                    *kept = Some(copy);
                }
            }
        }

        /// A get's callback: each reply counted, an error's as a sample's.
        unsafe extern "C" fn count_reply(_reply: *mut z_loaned_reply_t, context: *mut c_void) {
            (*context.cast::<Seen>())
                .replies
                .fetch_add(1, Ordering::SeqCst);
        }

        /// The world and what reached it, read around each write: a refusal that did not answer as
        /// its door documents, or that put anything on a link or before anyone, is kept and named
        /// with the others, so one run reads every door.
        struct Silence<'w> {
            world: &'w World,
            seen: &'w Seen,
            failed: Vec<String>,
        }

        impl Silence<'_> {
            /// The bytes the links carried since the last look, once the world rests.
            fn settle(&self) -> usize {
                self.world.turns_to_rest();
                self.world.take_carried()
            }

            /// Make `write`, which must answer `expected`, carry nothing and reach no one.
            fn refused(&mut self, what: &str, expected: ZResult, write: impl FnOnce() -> ZResult) {
                let _ = self.settle();
                let before = self.seen.count();
                let code = write();
                let carried = self.settle();
                let reached = self.seen.count() - before;
                if code != expected || carried != 0 || reached != 0 {
                    self.failed.push(format!(
                        "{what}: answered {code} for {expected}, {carried} bytes on the links, \
                         {reached} handed on"
                    ));
                }
            }

            /// Make `write`, a CONTROL a refusal is read against, which must answer `Z_OK`, be carried
            /// and reach its end: the instrument sees a write the door lets through.
            fn sent(&mut self, what: &str, write: impl FnOnce() -> ZResult) {
                let _ = self.settle();
                let before = self.seen.count();
                let code = write();
                let carried = self.settle();
                let reached = self.seen.count() - before;
                if code != Z_OK || carried == 0 || reached == 0 {
                    self.failed.push(format!(
                        "CONTROL {what}: answered {code}, {carried} bytes on the links, \
                         {reached} handed on"
                    ));
                }
            }
        }

        /// A one-byte payload of `0x42`.
        unsafe fn byte() -> z_owned_bytes_t {
            let mut bytes: z_owned_bytes_t = core::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut bytes, c"B".as_ptr()), Z_OK);
            bytes
        }

        /// A put's QoS stating a priority out of its range.
        fn priority_out_of_range() -> zext_qos_t {
            zext_qos_t {
                stated: ZEXT_QOS_PRIORITY,
                priority: 99,
                ..zext_qos_t::default()
            }
        }

        /// A reply closure counting into `seen`.
        unsafe fn replies_into(seen: &Seen) -> z_owned_closure_reply_t {
            let context = core::ptr::from_ref(seen).cast_mut().cast::<c_void>();
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut closure, Some(count_reply), None, context),
                Z_OK
            );
            closure
        }

        /// Every refusal the write doors document sends nothing: a peer that dialled a listening
        /// session, its publisher matched by the listener's subscriber and its querier by the
        /// listener's queryable, makes each refused put, delete and get, and the listener each
        /// refused reply to a query it kept; the links carry no byte of any and nothing reaches
        /// either end, while each door's write made whole (the CONTROL) is carried and reaches
        /// its end. One owned attachment moved into both a put's options and its statements is
        /// taken once, by the statements, and the put carries it once (`Z_OK`). Turned red by a
        /// door that hands the engine a write before its refusal is decided, such as a put whose
        /// attachment is stated twice, or by a moved value read twice.
        #[test]
        fn refused_writes_send_nothing() {
            let world = World::new();
            let seen = Seen::default();
            let context = core::ptr::from_ref(&seen).cast_mut().cast::<c_void>();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null
            // and is let go before the frame ends, and `seen` outlives both sessions.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let lzs = z_session_loan(&*listener);
                let mut subscriber = subscribe(lzs, "demo/silent/**", &seen.samples);
                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, Some(keep_first), None, context),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        lzs,
                        &mut queryable,
                        &key("demo/asked/**"),
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                world.peer_next_open();
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
                let zs = z_session_loan(&*dialler);
                let at = key("demo/silent/put");
                let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(zs, &mut publisher, &at, core::ptr::null()),
                    Z_OK
                );
                world.turns_until("the publisher matched", || matching(&publisher));
                let asked = key("demo/asked/x");
                // Replies handed on as they come: the kept query holds its Final, past which a
                // consolidating get would hold them.
                let mut querying: z_querier_options_t = core::mem::zeroed();
                z_querier_options_default(&mut querying);
                querying.consolidation = crate::get::z_query_consolidation_none();
                let mut querier: z_owned_querier_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_querier(zs, &mut querier, &asked, &mut querying),
                    Z_OK
                );
                world.turns_until("the querier matched", || {
                    let mut status = crate::matching::z_matching_status_t { matching: false };
                    z_querier_get_matching_status(z_querier_loan(&querier), &mut status) == Z_OK
                        && status.matching
                });
                let mut silence = Silence {
                    world: &world,
                    seen: &seen,
                    failed: Vec::new(),
                };
                let dialler_id = z_info_zid(zs);
                let listener_id = z_info_zid(lzs);
                let nobody = crate::zid::z_id_t { id: [0; 16] };

                // A put whose upstream options and statements both carry an attachment, reported
                // where `report` is not null.
                let put_both = |report: *mut zext_send_report_t| {
                    let mut options: z_put_options_t = core::mem::zeroed();
                    z_put_options_default(&mut options);
                    let mut own = byte();
                    options.attachment = z_bytes_move(&mut own);
                    let mut extra = byte();
                    let stated = zext_put_options_t {
                        attachment: z_bytes_move(&mut extra),
                        report,
                        ..zext_put_options_t::default()
                    };
                    let mut bytes = byte();
                    let code = zext_put(zs, &at, z_bytes_move(&mut bytes), &options, &stated);
                    assert!(
                        own.handle.is_null() && extra.handle.is_null() && bytes.handle.is_null(),
                        "the payload and both attachments spent"
                    );
                    code
                };
                silence.refused("zext_put, an attachment twice", Z_EINVAL, || {
                    put_both(core::ptr::null_mut())
                });
                let mut report = fresh_report();
                silence.refused("zext_put, an attachment twice, reported", Z_EINVAL, || {
                    put_both(&mut report)
                });
                if report.outcome != ZEXT_SEND_REFUSED {
                    silence.failed.push(format!(
                        "the twice-attached put reported {}",
                        report.outcome
                    ));
                }
                // A session's put stating `stated` on `on`.
                let put_on = |on: *const crate::z_loaned_session_t, stated: &zext_put_options_t| {
                    let mut bytes = byte();
                    zext_put(on, &at, z_bytes_move(&mut bytes), core::ptr::null(), stated)
                };
                let put_stated = |stated: &zext_put_options_t| put_on(zs, stated);
                let mut short = zext_send_report_t {
                    struct_size: 1,
                    ..fresh_report()
                };
                silence.refused("zext_put, a short report", Z_EINVAL, || {
                    put_stated(&zext_put_options_t {
                        report: &mut short,
                        ..zext_put_options_t::default()
                    })
                });
                silence.refused("zext_put, a struct short of its base", Z_EINVAL, || {
                    put_stated(&zext_put_options_t {
                        struct_size: 8,
                        ..zext_put_options_t::default()
                    })
                });
                silence.refused(
                    "zext_put, a QoS bit not named",
                    ZEXT_ERR_UNSUPPORTED,
                    || {
                        put_stated(&zext_put_options_t {
                            qos: zext_qos_t {
                                stated: 1 << 7,
                                ..zext_qos_t::default()
                            },
                            ..zext_put_options_t::default()
                        })
                    },
                );
                silence.refused("zext_put, a priority out of range", Z_EINVAL, || {
                    put_stated(&zext_put_options_t {
                        qos: priority_out_of_range(),
                        ..zext_put_options_t::default()
                    })
                });
                silence.refused("zext_put, an all-zero destination", Z_EINVAL, || {
                    put_stated(&zext_put_options_t {
                        destination: &nobody,
                        ..zext_put_options_t::default()
                    })
                });
                // The listener's targeted-publication is off: it addresses no write.
                silence.refused(
                    "zext_put, a destination the policy refuses",
                    ZEXT_ERR_POLICY_OFF,
                    || {
                        put_on(
                            lzs,
                            &zext_put_options_t {
                                destination: &dialler_id,
                                ..zext_put_options_t::default()
                            },
                        )
                    },
                );
                #[cfg(feature = "switch-doors")]
                silence.refused(
                    "zext_put, links the policy refuses",
                    ZEXT_ERR_POLICY_OFF,
                    || {
                        put_stated(&zext_put_options_t {
                            links: zext_link_set_t { slots: 1 },
                            ..zext_put_options_t::default()
                        })
                    },
                );
                #[cfg(feature = "publish-retry")]
                silence.refused(
                    "zext_put, a retry the policy refuses",
                    ZEXT_ERR_POLICY_OFF,
                    || {
                        put_stated(&zext_put_options_t {
                            retry: zext_retry_t {
                                attempts: 2,
                                delay_us: 0,
                            },
                            ..zext_put_options_t::default()
                        })
                    },
                );
                #[cfg(feature = "publication-targets")]
                {
                    let twice = [listener_id, listener_id];
                    let zero = [nobody];
                    let one = [listener_id];
                    for (what, expected, targets, count, destination) in [
                        (
                            "a set of no id",
                            Z_EINVAL,
                            one.as_ptr(),
                            0,
                            core::ptr::null(),
                        ),
                        (
                            "a set with an all-zero id",
                            Z_EINVAL,
                            zero.as_ptr(),
                            1,
                            core::ptr::null(),
                        ),
                        (
                            "a set repeating an id",
                            Z_EINVAL,
                            twice.as_ptr(),
                            2,
                            core::ptr::null(),
                        ),
                        (
                            "a count with no set",
                            Z_ERR_NULL,
                            core::ptr::null(),
                            1,
                            core::ptr::null(),
                        ),
                        (
                            "a set beside a destination",
                            Z_EINVAL,
                            one.as_ptr(),
                            1,
                            core::ptr::from_ref(&listener_id),
                        ),
                    ] {
                        silence.refused(&format!("zext_put, {what}"), expected, || {
                            put_stated(&zext_put_options_t {
                                targets,
                                target_count: count,
                                destination,
                                ..zext_put_options_t::default()
                            })
                        });
                    }
                    let set = [dialler_id];
                    silence.refused(
                        "zext_put, a set the policy refuses",
                        ZEXT_ERR_POLICY_OFF,
                        || {
                            put_on(
                                lzs,
                                &zext_put_options_t {
                                    targets: set.as_ptr(),
                                    target_count: 1,
                                    ..zext_put_options_t::default()
                                },
                            )
                        },
                    );
                }
                #[cfg(feature = "publication-reached-targets")]
                silence.refused(
                    "zext_put, a way to a set not named",
                    ZEXT_ERR_UNSUPPORTED,
                    || {
                        put_stated(&zext_put_options_t {
                            targets_mode: 7,
                            ..zext_put_options_t::default()
                        })
                    },
                );
                #[cfg(feature = "publication-fallback")]
                silence.refused(
                    "zext_put, a fallback with no destination",
                    ZEXT_ERR_UNSUPPORTED,
                    || {
                        put_stated(&zext_put_options_t {
                            fallback: ZEXT_WRITE_FALLBACK_GROUP,
                            ..zext_put_options_t::default()
                        })
                    },
                );
                silence.sent("zext_put, no payload", || {
                    zext_put(
                        zs,
                        &at,
                        core::ptr::null_mut(),
                        core::ptr::null(),
                        &zext_put_options_t::default(),
                    )
                });
                silence.sent("z_put, no payload", || {
                    z_put(zs, &at, core::ptr::null_mut(), core::ptr::null())
                });

                // The deletes of the session.
                silence.refused("zext_delete, a priority out of range", Z_EINVAL, || {
                    zext_delete(
                        zs,
                        &at,
                        core::ptr::null(),
                        &zext_delete_options_t {
                            qos: priority_out_of_range(),
                            ..zext_delete_options_t::default()
                        },
                    )
                });
                silence.refused("zext_delete, an all-zero destination", Z_EINVAL, || {
                    let mut extra = byte();
                    zext_delete(
                        zs,
                        &at,
                        core::ptr::null(),
                        &zext_delete_options_t {
                            destination: &nobody,
                            attachment: z_bytes_move(&mut extra),
                            ..zext_delete_options_t::default()
                        },
                    )
                });
                silence.refused(
                    "zext_delete, a destination the policy refuses",
                    ZEXT_ERR_POLICY_OFF,
                    || {
                        zext_delete(
                            lzs,
                            &at,
                            core::ptr::null(),
                            &zext_delete_options_t {
                                destination: &dialler_id,
                                ..zext_delete_options_t::default()
                            },
                        )
                    },
                );
                #[cfg(feature = "publish-retry")]
                silence.refused(
                    "zext_delete, a retry the policy refuses",
                    ZEXT_ERR_POLICY_OFF,
                    || {
                        zext_delete(
                            zs,
                            &at,
                            core::ptr::null(),
                            &zext_delete_options_t {
                                retry: zext_retry_t {
                                    attempts: 2,
                                    delay_us: 0,
                                },
                                ..zext_delete_options_t::default()
                            },
                        )
                    },
                );

                // The publisher's writes.
                let published = z_publisher_loan(&publisher);
                silence.refused("zext_publisher_put, an attachment twice", Z_EINVAL, || {
                    let mut options: z_publisher_put_options_t = core::mem::zeroed();
                    z_publisher_put_options_default(&mut options);
                    let mut own = byte();
                    options.attachment = z_bytes_move(&mut own);
                    let mut extra = byte();
                    let stated = zext_publisher_put_options_t {
                        attachment: z_bytes_move(&mut extra),
                        ..zext_publisher_put_options_t::default()
                    };
                    let mut bytes = byte();
                    zext_publisher_put(published, z_bytes_move(&mut bytes), &options, &stated)
                });
                silence.refused(
                    "zext_publisher_put, a destination",
                    ZEXT_ERR_UNSUPPORTED,
                    || {
                        let mut bytes = byte();
                        zext_publisher_put(
                            published,
                            z_bytes_move(&mut bytes),
                            core::ptr::null(),
                            &zext_publisher_put_options_t {
                                destination: &listener_id,
                                ..zext_publisher_put_options_t::default()
                            },
                        )
                    },
                );
                silence.refused(
                    "zext_publisher_put, a priority out of range",
                    Z_EINVAL,
                    || {
                        let mut bytes = byte();
                        zext_publisher_put(
                            published,
                            z_bytes_move(&mut bytes),
                            core::ptr::null(),
                            &zext_publisher_put_options_t {
                                qos: priority_out_of_range(),
                                ..zext_publisher_put_options_t::default()
                            },
                        )
                    },
                );
                #[cfg(feature = "publish-retry")]
                silence.refused(
                    "zext_publisher_put, a retry its policy refuses",
                    ZEXT_ERR_POLICY_OFF,
                    || {
                        let mut bytes = byte();
                        zext_publisher_put(
                            published,
                            z_bytes_move(&mut bytes),
                            core::ptr::null(),
                            &zext_publisher_put_options_t {
                                retry: zext_retry_t {
                                    attempts: 2,
                                    delay_us: 0,
                                },
                                ..zext_publisher_put_options_t::default()
                            },
                        )
                    },
                );
                silence.sent("z_publisher_put, no payload", || {
                    z_publisher_put(published, core::ptr::null_mut(), core::ptr::null())
                });
                silence.refused(
                    "zext_publisher_delete, a destination",
                    ZEXT_ERR_UNSUPPORTED,
                    || {
                        zext_publisher_delete(
                            published,
                            core::ptr::null(),
                            &zext_publisher_delete_options_t {
                                destination: &listener_id,
                                ..zext_publisher_delete_options_t::default()
                            },
                        )
                    },
                );
                silence.refused(
                    "zext_publisher_delete, a priority out of range",
                    Z_EINVAL,
                    || {
                        zext_publisher_delete(
                            published,
                            core::ptr::null(),
                            &zext_publisher_delete_options_t {
                                qos: priority_out_of_range(),
                                ..zext_publisher_delete_options_t::default()
                            },
                        )
                    },
                );

                // The querier's gets: one with no callback, and one of a querier nothing answers,
                // which its write filter holds back and answers Z_OK.
                silence.refused("z_querier_get, no callback", Z_ERR_NULL, || {
                    z_querier_get(
                        z_querier_loan(&querier),
                        c"".as_ptr(),
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                    )
                });
                let mut unanswered: z_owned_querier_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_querier(
                        zs,
                        &mut unanswered,
                        &key("demo/unasked/x"),
                        core::ptr::null_mut()
                    ),
                    Z_OK
                );
                silence.refused("z_querier_get, no queryable matching", Z_OK, || {
                    let mut replies = replies_into(&seen);
                    z_querier_get(
                        z_querier_loan(&unanswered),
                        c"".as_ptr(),
                        z_closure_reply_move(&mut replies),
                        core::ptr::null_mut(),
                    )
                });
                z_querier_drop(z_querier_move(&mut unanswered));
                silence.refused(
                    "z_querier_get, the querier dropped",
                    Z_ERR_SESSION_CLOSED,
                    || {
                        let mut replies = replies_into(&seen);
                        z_querier_get(
                            z_querier_loan(&unanswered),
                            c"".as_ptr(),
                            z_closure_reply_move(&mut replies),
                            core::ptr::null_mut(),
                        )
                    },
                );

                // CONTROL: each door's write made whole is carried and reaches its end.
                silence.sent("zext_put, an attachment once", || {
                    let mut extra = byte();
                    let stated = zext_put_options_t {
                        attachment: z_bytes_move(&mut extra),
                        ..zext_put_options_t::default()
                    };
                    let mut bytes = byte();
                    zext_put(
                        zs,
                        &at,
                        z_bytes_move(&mut bytes),
                        core::ptr::null(),
                        &stated,
                    )
                });
                // One owned attachment moved into both: a moved value is taken once, so the
                // second reads as no attachment and the put is made with the one.
                silence.sent("zext_put, one attachment moved into both", || {
                    let mut options: z_put_options_t = core::mem::zeroed();
                    z_put_options_default(&mut options);
                    let mut once = byte();
                    // One move of it, handed to both: a second borrow of the owned value would
                    // end the first move's pointer before the put reads it.
                    let moved_once = z_bytes_move(&mut once);
                    options.attachment = moved_once;
                    let stated = zext_put_options_t {
                        attachment: moved_once,
                        ..zext_put_options_t::default()
                    };
                    let mut bytes = byte();
                    zext_put(zs, &at, z_bytes_move(&mut bytes), &options, &stated)
                });
                let carried_once = seen
                    .samples
                    .lock()
                    .expect("the list")
                    .last()
                    .and_then(|sample| sample.attachment.clone());
                if carried_once.as_deref() != Some(&b"B"[..]) {
                    silence.failed.push(format!(
                        "the attachment moved into both was heard as {carried_once:?}"
                    ));
                }
                silence.sent("zext_delete", || {
                    zext_delete(
                        zs,
                        &at,
                        core::ptr::null(),
                        &zext_delete_options_t::default(),
                    )
                });
                silence.sent("z_delete", || z_delete(zs, &at, core::ptr::null()));
                silence.sent("zext_publisher_put", || {
                    let mut bytes = byte();
                    zext_publisher_put(
                        published,
                        z_bytes_move(&mut bytes),
                        core::ptr::null(),
                        &zext_publisher_put_options_t::default(),
                    )
                });
                silence.sent("z_publisher_delete", || {
                    z_publisher_delete(published, core::ptr::null())
                });
                silence.sent("z_querier_get", || {
                    let mut replies = replies_into(&seen);
                    z_querier_get(
                        z_querier_loan(&querier),
                        c"".as_ptr(),
                        z_closure_reply_move(&mut replies),
                        core::ptr::null_mut(),
                    )
                });

                // The replies to the query the listener kept.
                let mut kept = seen.kept.lock().expect("the slot").take();
                if let Some(query) = kept.as_ref().map(|kept| z_query_loan(kept)) {
                    let outside = key("demo/other/x");
                    silence.sent("z_query_reply, no payload", || {
                        z_query_reply(query, &asked, core::ptr::null_mut(), core::ptr::null())
                    });
                    silence.refused(
                        "z_query_reply, a key outside the query",
                        Z_ERR_KEYEXPR_NOT_MATCH,
                        || {
                            let mut bytes = byte();
                            z_query_reply(
                                query,
                                &outside,
                                z_bytes_move(&mut bytes),
                                core::ptr::null(),
                            )
                        },
                    );
                    silence.refused(
                        "z_query_reply, a key not in canon form, so outside the query",
                        Z_ERR_KEYEXPR_NOT_MATCH,
                        || {
                            let mut bytes = byte();
                            z_query_reply(
                                query,
                                &key("demo/asked//x"),
                                z_bytes_move(&mut bytes),
                                core::ptr::null(),
                            )
                        },
                    );
                    silence.refused(
                        "z_query_reply_del, a key outside the query",
                        Z_ERR_KEYEXPR_NOT_MATCH,
                        || z_query_reply_del(query, &outside, core::ptr::null()),
                    );
                    silence.sent("z_query_reply_err, no payload", || {
                        z_query_reply_err(query, core::ptr::null_mut(), core::ptr::null())
                    });
                    silence.sent("z_query_reply", || {
                        let mut bytes = byte();
                        z_query_reply(query, &asked, z_bytes_move(&mut bytes), core::ptr::null())
                    });
                    silence.sent("z_query_reply_err", || {
                        let mut bytes = byte();
                        z_query_reply_err(query, z_bytes_move(&mut bytes), core::ptr::null())
                    });
                } else {
                    silence
                        .failed
                        .push("no query was kept to reply to".to_owned());
                }
                if let Some(mut kept) = kept.take() {
                    z_query_drop(z_query_move(&mut kept));
                }

                let failed = core::mem::take(&mut silence.failed);
                z_querier_drop(z_querier_move(&mut querier));
                z_publisher_drop(z_publisher_move(&mut publisher));
                z_queryable_drop(z_queryable_move(&mut queryable));
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
                assert!(failed.is_empty(), "{}", failed.join("\n"));
            }
        }
    }

    /// A subscriber on `keyexpr` of `zs` that pushes what it hears into `heard`.
    unsafe fn subscribe(
        zs: *const crate::z_loaned_session_t,
        keyexpr: &'static str,
        heard: &Mutex<Vec<Heard>>,
    ) -> z_owned_subscriber_t {
        let ctx = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                zs,
                &mut subscriber,
                &key(keyexpr),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }

    /// A publisher of `zs` on `keyexpr` declared for the node `node` names (none for null),
    /// and what the door answered.
    unsafe fn declare_for(
        zs: *const crate::z_loaned_session_t,
        keyexpr: &'static str,
        node: *const crate::zid::z_id_t,
    ) -> (z_owned_publisher_t, ZResult) {
        let declaration = zext_publisher_options_t {
            destination: node,
            ..zext_publisher_options_t::default()
        };
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        let code = zext_declare_publisher(
            zs,
            &mut publisher,
            &key(keyexpr),
            core::ptr::null(),
            &declaration,
        );
        (publisher, code)
    }

    /// The matching status of `publisher`.
    unsafe fn matching(publisher: &z_owned_publisher_t) -> bool {
        let mut status = crate::matching::z_matching_status_t { matching: false };
        assert_eq!(
            crate::matching::z_publisher_get_matching_status(
                z_publisher_loan(publisher),
                &mut status
            ),
            Z_OK
        );
        status.matching
    }

    /// Whether every byte of `block` is zero: an owned block a refused declaration left null.
    fn is_null<T>(block: &T) -> bool {
        // SAFETY: `block` is a live value of `size_of::<T>()` bytes, read as bytes.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                core::ptr::from_ref(block).cast::<u8>(),
                core::mem::size_of::<T>(),
            )
        };
        bytes.iter().all(|byte| *byte == 0)
    }

    /// A session two nodes dialled declares a publisher for one of them: every put of it reaches
    /// that node and not the other, which hears a plain put made after it on its own link (the
    /// CONTROL); its matching status counts that node's subscribers alone, so a publisher for it
    /// on a key only the other node subscribes to matches nothing and its put does not reach that
    /// other, while a plain publisher on that key matches and a plain put after it is heard (the
    /// CONTROLs). A write of it that names a node of its
    /// own is refused, and so is a change of its locality, which reads back as remote. A session
    /// whose `targeted-publication` is off declares no such publisher, nor does an engine that
    /// cannot address one. Turned red by a declaration whose node does not reach the write filter
    /// (`RowAsk::WriteFilter`'s `node`), a put that does not read it (`Reach::of_row`), or a matching
    /// status that counts every face (`declares_at`).
    #[test]
    fn a_publisher_declared_for_one_node_writes_to_it_alone() {
        let world = World::new();
        let (to_x, to_y) = (
            Mutex::new(Vec::<Heard>::new()),
            Mutex::new(Vec::<Heard>::new()),
        );
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let hub = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
            let x = open(&world, Z_CONFIG_CONNECT_KEY, c"off");
            let y = open(&world, Z_CONFIG_CONNECT_KEY, c"off");
            let mut subscribers = [
                subscribe(z_session_loan(&*x), "demo/addr/both/**", &to_x),
                subscribe(z_session_loan(&*y), "demo/addr/both/**", &to_y),
                subscribe(z_session_loan(&*y), "demo/addr/y/**", &to_y),
            ];
            let zs = z_session_loan(&*hub);
            let ready = key("demo/addr/both/ready");
            world.turns_until("both links", || {
                let mut bytes = payload();
                z_put(zs, &ready, z_bytes_move(&mut bytes), core::ptr::null());
                !heard_on(&to_x, "demo/addr/both/ready").is_empty()
                    && !heard_on(&to_y, "demo/addr/both/ready").is_empty()
            });
            let x_id = z_info_zid(z_session_loan(&*x));
            let hub_id = z_info_zid(zs);

            // A session whose policy is off declares none, and leaves the block null.
            let (refused, code) = declare_for(z_session_loan(&*x), "demo/addr/both/off", &hub_id);
            assert_eq!(code, ZEXT_ERR_POLICY_OFF);
            assert!(is_null(&refused), "a refused publisher is left null");

            let (mut publisher, code) = declare_for(zs, "demo/addr/both/one", &x_id);
            assert_eq!(code, Z_OK);
            world.turns_until("the publisher to match", || matching(&publisher));

            // A write of it naming a node of its own is refused.
            let mut report = fresh_report();
            let stated = zext_publisher_put_options_t {
                destination: &x_id,
                report: &mut report,
                ..zext_publisher_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                ZEXT_ERR_UNSUPPORTED
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);

            #[cfg(feature = "publisher-settings")]
            {
                use crate::publisher_settings::{
                    zext_publisher_get_settings, zext_publisher_set_settings,
                    zext_publisher_settings_t, ZEXT_QOS_DESTINATION,
                };
                let mut read = zext_publisher_settings_t {
                    struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                    ..zext_publisher_settings_t::default()
                };
                assert_eq!(
                    zext_publisher_get_settings(z_publisher_loan(&publisher), &mut read),
                    Z_OK
                );
                assert_eq!(
                    read.allowed_destination,
                    wz_session_core::locality::Locality::Remote as u8,
                    "a publisher for one node reaches none of the session's own"
                );
                let any = zext_publisher_settings_t {
                    struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                    stated: ZEXT_QOS_DESTINATION,
                    allowed_destination: wz_session_core::locality::Locality::Any as u8,
                    ..zext_publisher_settings_t::default()
                };
                assert_eq!(
                    zext_publisher_set_settings(z_publisher_loan(&publisher), &any),
                    Z_EINVAL,
                    "a publisher for one node is given no reach of the session's own"
                );
            }

            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK
            );
            world.turns_until("the addressed put", || {
                !heard_on(&to_x, "demo/addr/both/one").is_empty()
            });
            let after = key("demo/addr/both/after");
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &after, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            world.turns_until("the CONTROL", || {
                !heard_on(&to_y, "demo/addr/both/after").is_empty()
            });
            assert!(
                heard_on(&to_y, "demo/addr/both/one").is_empty(),
                "the other node heard no put of a publisher for the first"
            );
            z_publisher_drop(z_publisher_move(&mut publisher));

            // Its matching status counts the one node: nothing matches on a key only the
            // other node subscribes to.
            let (mut plain, code) = declare_for(zs, "demo/addr/y/only", core::ptr::null());
            assert_eq!(code, Z_OK, "no destination is z_declare_publisher");
            world.turns_until("CONTROL: the plain publisher to match", || matching(&plain));
            z_publisher_drop(z_publisher_move(&mut plain));
            let (mut lonely, code) = declare_for(zs, "demo/addr/y/only", &x_id);
            assert_eq!(code, Z_OK);
            assert!(
                !matching(&lonely),
                "the node it is for subscribes to nothing there"
            );
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&lonely),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK
            );
            let after = key("demo/addr/y/after");
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &after, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            world.turns_until("the CONTROL after it", || {
                !heard_on(&to_y, "demo/addr/y/after").is_empty()
            });
            assert!(
                heard_on(&to_y, "demo/addr/y/only").is_empty(),
                "a put for the first node reached the one that subscribes"
            );
            z_publisher_drop(z_publisher_move(&mut lonely));

            for subscriber in &mut subscribers {
                z_subscriber_drop(z_subscriber_move(subscriber));
            }
            world.end([y, x, hub]);
        }
    }

    /// A write that asks its own report alone reads no route while no link is there to take it, a
    /// session's put and delete and a put that states a retry alike, and is `Z_OK` as its upstream
    /// twin is; a publisher's put, which nothing matches, reads held back. The CONTROL is the same
    /// writes with a node linked: each reads sent. Turned red by a write that reads sent with no link
    /// up, and by one refused for a report its program did not ask (`LinkReport::goes_without`).
    #[cfg(feature = "publication-fallback")]
    #[test]
    fn a_write_that_asks_its_own_report_alone_reads_no_route_with_no_link_up() {
        let world = World::new();
        let heard = Mutex::new(Vec::<Heard>::new());
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            #[cfg(feature = "publish-retry")]
            let also = &[(c"publisher-admission-retry", c"on")];
            #[cfg(not(feature = "publish-retry"))]
            let also = &[];
            let hub = open_stating(&world, Z_CONFIG_LISTEN_KEY, c"off", also);
            let zs = z_session_loan(&*hub);
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &key("demo/alone/a"), core::ptr::null()),
                Z_OK
            );
            let outcomes = || {
                let mut outcomes = Vec::new();
                let mut report = fresh_report();
                let stated = zext_put_options_t {
                    report: &mut report,
                    ..zext_put_options_t::default()
                };
                let mut bytes = payload();
                let put_key = key("demo/alone/a");
                let code = zext_put(
                    zs,
                    &put_key,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                outcomes.push(("put", code, report.outcome));
                #[cfg(feature = "publish-retry")]
                {
                    let mut report = fresh_report();
                    let stated = zext_put_options_t {
                        report: &mut report,
                        retry: zext_retry_t {
                            attempts: 1,
                            delay_us: 0,
                        },
                        ..zext_put_options_t::default()
                    };
                    let mut bytes = payload();
                    let code = zext_put(
                        zs,
                        &put_key,
                        z_bytes_move(&mut bytes),
                        core::ptr::null(),
                        &stated,
                    );
                    outcomes.push(("retried put", code, report.outcome));
                }
                let mut report = fresh_report();
                let stated = zext_delete_options_t {
                    report: &mut report,
                    ..zext_delete_options_t::default()
                };
                let code = zext_delete(zs, &put_key, core::ptr::null(), &stated);
                outcomes.push(("delete", code, report.outcome));
                let mut report = fresh_report();
                let stated = zext_publisher_put_options_t {
                    report: &mut report,
                    ..zext_publisher_put_options_t::default()
                };
                let mut bytes = payload();
                let code = zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                outcomes.push(("publisher's put", code, report.outcome));
                outcomes
            };
            for (write, code, outcome) in outcomes() {
                let expected = match write {
                    "publisher's put" => ZEXT_SEND_HELD_BACK,
                    _ => ZEXT_SEND_NO_ROUTE,
                };
                assert_eq!((code, outcome), (Z_OK, expected), "{write}");
            }

            let x = open(&world, Z_CONFIG_CONNECT_KEY, c"off");
            let mut subscriber = subscribe(z_session_loan(&*x), "demo/alone/**", &heard);
            world.turns_until("a put to be heard", || {
                let mut bytes = payload();
                z_put(
                    zs,
                    &key("demo/alone/ready"),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                );
                !heard_on(&heard, "demo/alone/ready").is_empty()
            });
            for (write, code, outcome) in outcomes() {
                assert_eq!((code, outcome), (Z_OK, ZEXT_SEND_SENT), "CONTROL: {write}");
            }
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_publisher_drop(z_publisher_move(&mut publisher));
        }
    }

    /// One write a hub addresses to a set of the nodes that dialled it: a put to both reaches each
    /// once; a put to one reaches it and not the other, which hears a plain put made after it on
    /// its own link (the CONTROL); a put to a set one node of which no link reaches is sent to
    /// none (`ZEXT_SEND_NO_ROUTE`, `Z_OK`) while the CONTROL after it reaches both; a set that
    /// repeats an id is `Z_EINVAL`. A publisher's write to a set reaches only the set, the plain
    /// put after it reaching both; a publisher declared for one node, or of a session whose
    /// `targeted-publication` is off, is refused a set, as is a session's own write there. Turned
    /// red by a set sent to some of its nodes, to every node, or past the policy.
    #[cfg(feature = "publication-targets")]
    #[test]
    fn a_write_to_a_set_of_nodes_reaches_each_of_them_or_none() {
        let world = World::new();
        let (to_x, to_y) = (
            Mutex::new(Vec::<Heard>::new()),
            Mutex::new(Vec::<Heard>::new()),
        );
        let count = |heard: &Mutex<Vec<Heard>>, key: &str| heard_on(heard, key).len();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let hub = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
            let x = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
            let y = open(&world, Z_CONFIG_CONNECT_KEY, c"off");
            let mut subscribers = [
                subscribe(z_session_loan(&*x), "demo/set/**", &to_x),
                subscribe(z_session_loan(&*y), "demo/set/**", &to_y),
            ];
            let zs = z_session_loan(&*hub);
            let ready = key("demo/set/ready");
            world.turns_until("both links", || {
                let mut bytes = payload();
                z_put(zs, &ready, z_bytes_move(&mut bytes), core::ptr::null());
                count(&to_x, "demo/set/ready") > 0 && count(&to_y, "demo/set/ready") > 0
            });
            let x_id = z_info_zid(z_session_loan(&*x));
            let y_id = z_info_zid(z_session_loan(&*y));
            let hub_id = z_info_zid(zs);
            let nobody = crate::zid::z_id_t { id: [0xee; 16] };
            let put_to = |keyexpr: &'static str, set: &[crate::zid::z_id_t]| {
                let mut report = fresh_report();
                let stated = zext_put_options_t {
                    targets: set.as_ptr(),
                    target_count: set.len(),
                    report: &mut report,
                    ..zext_put_options_t::default()
                };
                let mut bytes = payload();
                let code = zext_put(
                    zs,
                    &key(keyexpr),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                assert!(bytes.handle.is_null(), "its payload spent");
                (code, report.outcome)
            };
            let plain = |keyexpr: &'static str| {
                let mut bytes = payload();
                assert_eq!(
                    z_put(
                        zs,
                        &key(keyexpr),
                        z_bytes_move(&mut bytes),
                        core::ptr::null()
                    ),
                    Z_OK
                );
            };

            // Both nodes, each once.
            assert_eq!(
                put_to("demo/set/both", &[x_id, y_id]),
                (Z_OK, ZEXT_SEND_SENT)
            );
            world.turns_until("the put to both", || {
                count(&to_x, "demo/set/both") > 0 && count(&to_y, "demo/set/both") > 0
            });
            world.turns_to_rest();
            assert_eq!(
                (count(&to_x, "demo/set/both"), count(&to_y, "demo/set/both")),
                (1, 1),
                "each node once"
            );

            // One node of the two.
            assert_eq!(put_to("demo/set/one", &[x_id]), (Z_OK, ZEXT_SEND_SENT));
            plain("demo/set/after-one");
            world.turns_until("the put to one and the CONTROL", || {
                count(&to_x, "demo/set/one") > 0 && count(&to_y, "demo/set/after-one") > 0
            });
            assert_eq!(count(&to_y, "demo/set/one"), 0, "the other node heard none");

            // A set one node of which nothing reaches: sent to none.
            assert_eq!(
                put_to("demo/set/none", &[x_id, nobody]),
                (Z_OK, ZEXT_SEND_NO_ROUTE)
            );
            plain("demo/set/after-none");
            world.turns_until("the CONTROL after the set no link reaches", || {
                count(&to_x, "demo/set/after-none") > 0 && count(&to_y, "demo/set/after-none") > 0
            });
            assert_eq!(
                (count(&to_x, "demo/set/none"), count(&to_y, "demo/set/none")),
                (0, 0),
                "all of the set or none of it"
            );

            // A repeated id is the program's mistake.
            assert_eq!(
                put_to("demo/set/repeated", &[x_id, x_id]),
                (Z_EINVAL, ZEXT_SEND_REFUSED)
            );

            // A session whose policy is off addresses no set.
            let mut report = fresh_report();
            let set = [hub_id];
            let stated = zext_put_options_t {
                targets: set.as_ptr(),
                target_count: set.len(),
                report: &mut report,
                ..zext_put_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    z_session_loan(&*y),
                    &key("demo/set/off"),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                ZEXT_ERR_POLICY_OFF
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);

            // A publisher's write to a set reaches only the set; its plain put after it, both.
            let (mut publisher, code) = declare_for(zs, "demo/set/publisher", core::ptr::null());
            assert_eq!(code, Z_OK);
            world.turns_until("the publisher to match", || matching(&publisher));
            let publisher_put = |publisher: &z_owned_publisher_t, set: &[crate::zid::z_id_t]| {
                let mut report = fresh_report();
                let stated = zext_publisher_put_options_t {
                    targets: set.as_ptr(),
                    target_count: set.len(),
                    report: &mut report,
                    ..zext_publisher_put_options_t::default()
                };
                let mut bytes = payload();
                let code = zext_publisher_put(
                    z_publisher_loan(publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                (code, report.outcome)
            };
            assert_eq!(publisher_put(&publisher, &[y_id]), (Z_OK, ZEXT_SEND_SENT));
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK
            );
            world.turns_until("the publisher's put to y and its plain put", || {
                count(&to_y, "demo/set/publisher") == 2 && count(&to_x, "demo/set/publisher") == 1
            });
            world.turns_to_rest();
            assert_eq!(
                (
                    count(&to_x, "demo/set/publisher"),
                    count(&to_y, "demo/set/publisher")
                ),
                (1, 2),
                "x heard the plain put alone"
            );
            z_publisher_drop(z_publisher_move(&mut publisher));

            // A publisher declared for one node goes to it alone, and is refused a set.
            let (mut addressed, code) = declare_for(zs, "demo/set/addressed", &x_id);
            assert_eq!(code, Z_OK);
            assert_eq!(
                publisher_put(&addressed, &[x_id, y_id]),
                (Z_EINVAL, ZEXT_SEND_REFUSED)
            );
            z_publisher_drop(z_publisher_move(&mut addressed));

            // A publisher of a session whose policy is off is refused a set.
            let (mut unaddressed, code) =
                declare_for(z_session_loan(&*y), "demo/set/off", core::ptr::null());
            assert_eq!(code, Z_OK);
            assert_eq!(
                publisher_put(&unaddressed, &[hub_id]),
                (ZEXT_ERR_POLICY_OFF, ZEXT_SEND_REFUSED)
            );
            z_publisher_drop(z_publisher_move(&mut unaddressed));

            for subscriber in &mut subscribers {
                z_subscriber_drop(z_subscriber_move(subscriber));
            }
            world.end([y, x, hub]);
        }
    }

    /// One write a hub addresses to a list of the nodes that dialled it (`ZEXT_TARGETS_REACHED`): a
    /// list that names one of them twice beside a node no link reaches reaches that one once and not
    /// the other, which hears a plain put made after it (the CONTROL), and its link report has that
    /// link's one entry; an empty list, and one of which no node is reached, are sent to none
    /// (`ZEXT_SEND_NO_ROUTE`, `Z_OK`). A publisher's write to a list goes as a session's, a publisher
    /// declared for one node is refused one, and so is a session whose `targeted-publication` is off,
    /// an empty list among them, each whether or not a plan of the publisher stands. The publisher's
    /// second write to a list, and its delete that asks what became of it on each link, are sent
    /// from the plan its first made, each put with the attachment it brings. Turned red by a list
    /// judged as a set, by an empty one sent to every node, by a list past the policy, by a plan
    /// that sends what the door refuses (`publisher_write`), or by an attachment that turns the write
    /// from the plan (`WriteStatements::goes_by_plan`).
    #[cfg(feature = "publication-reached-targets")]
    #[test]
    fn a_write_to_a_list_of_nodes_reaches_each_of_them_that_is_reached() {
        use crate::link_report::{zext_link_outcome_t, zext_link_report_t};
        use crate::pubsub::send_rows::kept;
        let world = World::new();
        let (to_x, to_y, to_hub) = (
            Mutex::new(Vec::<Heard>::new()),
            Mutex::new(Vec::<Heard>::new()),
            Mutex::new(Vec::<Heard>::new()),
        );
        let count = |heard: &Mutex<Vec<Heard>>, key: &str| heard_on(heard, key).len();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let hub = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
            let x = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
            let y = open(&world, Z_CONFIG_CONNECT_KEY, c"off");
            let mut subscribers = [
                subscribe(z_session_loan(&*x), "demo/list/**", &to_x),
                subscribe(z_session_loan(&*y), "demo/list/**", &to_y),
            ];
            let zs = z_session_loan(&*hub);
            let ready = key("demo/list/ready");
            world.turns_until("both links", || {
                let mut bytes = payload();
                z_put(zs, &ready, z_bytes_move(&mut bytes), core::ptr::null());
                count(&to_x, "demo/list/ready") > 0 && count(&to_y, "demo/list/ready") > 0
            });
            let x_id = z_info_zid(z_session_loan(&*x));
            let nobody = crate::zid::z_id_t { id: [0xee; 16] };
            let put_to = |zs, keyexpr: &'static str, list: &[crate::zid::z_id_t]| {
                let mut entries: [zext_link_outcome_t; 2] = core::mem::zeroed();
                let mut links = zext_link_report_t {
                    struct_size: core::mem::size_of::<zext_link_report_t>(),
                    reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                    entries: entries.as_mut_ptr(),
                    capacity: entries.len(),
                    count: 7,
                    past_capacity: 7,
                    group_entries: 0,
                    reserved_group_entries: [0; 7],
                };
                let mut report = fresh_report();
                let stated = zext_put_options_t {
                    targets: list.as_ptr(),
                    target_count: list.len(),
                    targets_mode: ZEXT_TARGETS_REACHED,
                    report: &mut report,
                    link_report: &mut links,
                    ..zext_put_options_t::default()
                };
                let mut bytes = payload();
                let code = zext_put(
                    zs,
                    &key(keyexpr),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                assert!(bytes.handle.is_null(), "its payload spent");
                assert_eq!(links.past_capacity, 0);
                let noted: Vec<_> = entries[..links.count]
                    .iter()
                    .map(|entry| (entry.outcome, entry.node.id))
                    .collect();
                (code, report.outcome, noted)
            };

            assert_eq!(
                put_to(zs, "demo/list/some", &[x_id, nobody, x_id]),
                (Z_OK, ZEXT_SEND_SENT, vec![(ZEXT_SEND_SENT, x_id.id)])
            );
            let none = (Z_OK, ZEXT_SEND_NO_ROUTE, vec![]);
            assert_eq!(put_to(zs, "demo/list/none", &[]), none, "an empty list");
            assert_eq!(put_to(zs, "demo/list/none", &[nobody]), none);
            let after = key("demo/list/after");
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &after, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            world.turns_until("the CONTROL after the lists", || {
                count(&to_x, "demo/list/after") > 0 && count(&to_y, "demo/list/after") > 0
            });
            world.turns_to_rest();
            assert_eq!(
                (
                    count(&to_x, "demo/list/some"),
                    count(&to_y, "demo/list/some")
                ),
                (1, 0),
                "the node reached, once"
            );
            assert_eq!(
                (
                    count(&to_x, "demo/list/none"),
                    count(&to_y, "demo/list/none")
                ),
                (0, 0)
            );

            // A session whose policy is off addresses no list, an empty one among them.
            let off = (ZEXT_ERR_POLICY_OFF, ZEXT_SEND_REFUSED, vec![]);
            assert_eq!(put_to(z_session_loan(&*y), "demo/list/off", &[]), off);

            let (mut publisher, code) = declare_for(zs, "demo/list/publisher", core::ptr::null());
            assert_eq!(code, Z_OK);
            world.turns_until("the publisher to match", || matching(&publisher));
            let (mut addressed, code) = declare_for(zs, "demo/list/addressed", &x_id);
            assert_eq!(code, Z_OK);
            // How many of its writes a plan sent, past what it answers and reports. Each brings an
            // attachment beside its list.
            let publisher_put = |publisher: &z_owned_publisher_t, list: &[crate::zid::z_id_t]| {
                let before = kept();
                let (mut report, mut extra) = (fresh_report(), payload());
                let stated = zext_publisher_put_options_t {
                    attachment: z_bytes_move(&mut extra),
                    targets: list.as_ptr(),
                    target_count: list.len(),
                    targets_mode: ZEXT_TARGETS_REACHED,
                    report: &mut report,
                    ..zext_publisher_put_options_t::default()
                };
                let mut bytes = payload();
                let code = zext_publisher_put(
                    z_publisher_loan(publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                assert!(extra.handle.is_null(), "its attachment spent");
                (code, report.outcome, kept() - before)
            };
            let bare_put = |publisher: &z_owned_publisher_t| {
                let (before, mut bytes) = (kept(), payload());
                let code = crate::pubsub::z_publisher_put(
                    z_publisher_loan(publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                );
                (code, kept() - before)
            };
            for planned in 0..2 {
                assert_eq!(
                    publisher_put(&publisher, &[nobody, x_id]),
                    (Z_OK, ZEXT_SEND_SENT, planned),
                    "the second by the plan the first made"
                );
                assert_eq!(
                    publisher_put(&publisher, &[nobody]),
                    (Z_OK, ZEXT_SEND_NO_ROUTE, 0)
                );
            }
            // A delete of a priority of its own that asks what became of it on each link.
            let mut entries: [zext_link_outcome_t; 2] = core::mem::zeroed();
            let mut links: zext_link_report_t = core::mem::zeroed();
            links.struct_size = core::mem::size_of::<zext_link_report_t>();
            links.entries = entries.as_mut_ptr();
            links.capacity = entries.len();
            let deleting = zext_publisher_delete_options_t {
                qos: zext_qos_t {
                    stated: ZEXT_QOS_PRIORITY,
                    priority: 2,
                    ..zext_qos_t::default()
                },
                link_report: &mut links,
                ..zext_publisher_delete_options_t::default()
            };
            let before = kept();
            assert_eq!(
                zext_publisher_delete(z_publisher_loan(&publisher), core::ptr::null(), &deleting),
                Z_OK
            );
            assert_eq!(kept() - before, 1, "a delete, by the plan");
            assert_eq!(links.count, 2, "one entry a link");
            assert!(entries.iter().all(|entry| entry.outcome == ZEXT_SEND_SENT));

            world.turns_until("the addressed publisher to match", || matching(&addressed));
            for planned in 0..2 {
                assert_eq!(
                    bare_put(&addressed),
                    (Z_OK, planned),
                    "the second by the plan the first made, which admits no list either"
                );
                assert_eq!(
                    publisher_put(&addressed, &[]),
                    (Z_EINVAL, ZEXT_SEND_REFUSED, 0),
                    "a publisher declared for one node"
                );
                assert_eq!(
                    publisher_put(&addressed, &[x_id]),
                    (Z_EINVAL, ZEXT_SEND_REFUSED, 0),
                    "its own node named"
                );
            }

            // A publisher of the session whose policy is off, with a plan and without.
            let mut to_hub_of = subscribe(zs, "demo/listoff/**", &to_hub);
            let (mut barred, code) = declare_for(
                z_session_loan(&*y),
                "demo/listoff/publisher",
                core::ptr::null(),
            );
            assert_eq!(code, Z_OK);
            world.turns_until("the barred publisher to match", || matching(&barred));
            for planned in 0..2 {
                assert_eq!(bare_put(&barred), (Z_OK, planned), "CONTROL: its plan");
                assert_eq!(
                    publisher_put(&barred, &[nobody]),
                    (ZEXT_ERR_POLICY_OFF, ZEXT_SEND_REFUSED, 0)
                );
            }
            z_publisher_drop(z_publisher_move(&mut barred));
            z_subscriber_drop(z_subscriber_move(&mut to_hub_of));

            world.turns_until("the publisher's writes to arrive", || {
                count(&to_x, "demo/list/publisher") >= 3 && count(&to_y, "demo/list/publisher") > 0
            });
            world.turns_to_rest();
            assert_eq!(
                (
                    count(&to_x, "demo/list/publisher"),
                    count(&to_y, "demo/list/publisher")
                ),
                (3, 1),
                "two puts to the one listed, and the delete to both"
            );
            for put in &heard_on(&to_x, "demo/list/publisher")[..2] {
                assert_eq!(put.attachment.as_deref(), Some(&b"x"[..]), "either way");
            }
            let deleted = &heard_on(&to_y, "demo/list/publisher")[0];
            assert_eq!((deleted.kind, deleted.priority), (Z_SAMPLE_KIND_DELETE, 2));
            z_publisher_drop(z_publisher_move(&mut addressed));
            z_publisher_drop(z_publisher_move(&mut publisher));
            for subscriber in &mut subscribers {
                z_subscriber_drop(z_subscriber_move(subscriber));
            }
            world.end([y, x, hub]);
        }
    }
}
