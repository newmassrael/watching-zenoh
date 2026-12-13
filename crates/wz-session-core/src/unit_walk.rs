// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The walk of a datagram's transport messages one after the other where the datagram lies, and
//! the read of each message's head: one body for a link's receive (`drive`) and a group
//! member's (`multicast_rx`), each reading the messages the walk hands it ([`Units`]).
//!
//! The walk is generic over its reader and inlined into each receive, so a message is read by a
//! direct call; where a build reads both kinds (`wz_group_walk`) the head read is out of line,
//! one body in the image.

use wz_codecs::wire_const;

use crate::ext_admit::ExtAdmission;
use crate::inbound::{FrameHead, InPlaceExtChain};

/// Why a receive refused a `Frame` or a `Fragment` whole (`drive::DatagramPath::Refused`): a
/// link's session takes the machine's `framing.error` arm, as both reference implementations end
/// a batch they cannot read; a group member has no session to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A `Frame` whose head does not decode: the error its decode gave is reported.
    FrameHead,
    /// A `Frame` whose own extension chain a participant must refuse.
    FrameExt,
    /// A `Fragment` whose head does not decode: the error its decode gave is reported.
    FragmentHead,
    /// A `Fragment` whose own extension chain a participant must refuse.
    FragmentExt,
}

/// The head of the transport message at the front of a unit ([`read_head`]).
pub(crate) enum Head {
    /// An admissible `Frame`: its head, and where in the unit its payload starts.
    Frame(FrameHead<InPlaceExtChain>, usize),
    /// An admissible `Fragment`: its head, and where in the unit its payload starts. A build
    /// that reassembles none reads a `Fragment` by the control arm, as one more message it reads
    /// no data from.
    #[cfg(feature = "reassembly")]
    Fragment(crate::inbound::FragmentHead<InPlaceExtChain>, usize),
    /// A lean lowlatency unit, the whole of it a batch: what a link's receive reads a unit of an
    /// established lean session as, ahead of its head ([`read_head`] answers none).
    #[cfg(all(feature = "transport-lowlatency", feature = "session-unicast"))]
    Lean,
    /// Any other message, which carries no data: the receive's control arm reads it.
    Control,
    /// A `Frame` or a `Fragment` refused whole, with the error its head's decode gave, or none
    /// for a head that decoded and whose own extension chain must be refused.
    Refused(Refused, Option<crate::parse_error::InboundParseError>),
}

/// The head of the message at `unit`'s front, by the id its header names, read once where the
/// unit lies: a `Frame`'s, and a `Fragment`'s in a build that reassembles, judged by its own
/// extension chain under `rules`, as zenoh's decode of either refuses a chain with a mandatory
/// entry it does not know; every other id is the control arm's.
// Out of line where a link's receive and a member's both read a head here; where only a link's
// does, inlined into its read of a unit as if written there.
#[cfg_attr(wz_group_walk, inline(never))]
#[cfg_attr(not(wz_group_walk), inline)]
pub(crate) fn read_head(rules: crate::ext_admit::ChainRules, unit: &[u8]) -> Head {
    match unit.first().map(|header| header & 0x1F) {
        Some(wire_const::T_MID_FRAME) => match crate::inbound::frame_head_in_place(rules, unit) {
            Err(error) => Head::Refused(Refused::FrameHead, Some(error)),
            Ok((head, payload_at)) => match head.ext_admission() {
                ExtAdmission::Admissible => Head::Frame(head, payload_at),
                _ => Head::Refused(Refused::FrameExt, None),
            },
        },
        #[cfg(feature = "reassembly")]
        Some(wire_const::T_MID_FRAGMENT) => {
            match crate::inbound::fragment_head_in_place(rules, unit) {
                Err(error) => Head::Refused(Refused::FragmentHead, Some(error)),
                Ok((head, payload_at)) => match head.ext_admission() {
                    ExtAdmission::Admissible => Head::Fragment(head, payload_at),
                    _ => Head::Refused(Refused::FragmentExt, None),
                },
            }
        }
        _ => Head::Control,
    }
}

/// The receive a walk of a datagram ([`walk_units`]) hands each transport message to.
pub(crate) trait Units {
    /// Read the message at the front of `unit`, the rest of the datagram from it, its records
    /// read from `record` where an earlier walk stopped inside it (the first message alone):
    /// how many bytes of the datagram the message was, and whether the read stopped inside it
    /// before a record. A message that reads to the end of its unit, or whose extent is unknown,
    /// answers the rest or nothing, and the walk ends there.
    fn unit(&mut self, unit: &[u8], record: Option<usize>) -> (usize, bool);

    /// Whether the host takes another message, asked between two of them where the receive keeps
    /// its datagram.
    fn takes_another(&mut self) -> bool;
}

/// Where a walk of a datagram stopped before its end ([`walk_units`]): the message to read next,
/// as its offset in the datagram, and where its next record starts, as an offset in that message,
/// when the walk stopped inside a `Frame`.
pub(crate) type UnitsStop = (usize, Option<usize>);

/// Walk `datagram`'s transport messages one after the other where it lies, `units` reading
/// each, as upstream's batch walk reads a batch: nothing of it is copied to wait for a later turn.
///
/// `from` is where an earlier walk of the same datagram stopped. With `may_stop` (a receive that
/// keeps its datagram) the host is asked before each message after the first whether it takes
/// another, and a datagram read to its end has nothing left; without it the first message is read
/// whatever the datagram holds, an empty one too. Answers where the walk stopped, `None` where it
/// went to the end.
#[inline]
pub(crate) fn walk_units<U: Units + ?Sized>(
    datagram: &[u8],
    from: Option<UnitsStop>,
    may_stop: bool,
    units: &mut U,
) -> Option<UnitsStop> {
    let mut at = from.map_or(0, |(unit, _)| unit);
    let mut next_record = from.and_then(|(_, record)| record);
    if may_stop && at >= datagram.len() {
        return None;
    }
    while let Some(rest) = datagram.get(at..) {
        let (used, stopped) = units.unit(rest, next_record.take());
        if stopped {
            return Some((at, Some(used)));
        }
        if used == 0 {
            break;
        }
        at = at.saturating_add(used);
        if at >= datagram.len() {
            break;
        }
        if may_stop && !units.takes_another() {
            return Some((at, None));
        }
    }
    None
}
