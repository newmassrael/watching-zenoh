// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The walk of a datagram's transport messages one after the other where the datagram lies, and
//! the read of each message's head: one source for a link's receive (`drive`) and a group
//! member's (`multicast_rx`).
//!
//! The walk is generic over the receive's read of a message and inlined into each receive, so a
//! build that reads only a link's datagrams compiles the walk and the head read as if written in
//! its dispatch. Where a build reads both kinds (`wz_group_walk`) the head read is out of line,
//! one body for both, and a link's receive reads the head of its traffic, a `Frame` that carries no
//! chain, ahead of it.

use wz_codecs::wire_const;

use crate::driver_loop::EventSink;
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
// Inlined where one receive reads it, whose arm is then taken from the read itself; a `Fragment`'s
// is read out of line (`inbound::fragment_head_in_place`).
#[cfg_attr(wz_group_walk, inline(never))]
#[cfg_attr(not(wz_group_walk), inline(always))]
pub(crate) fn read_head(rules: crate::ext_admit::ChainRules, unit: &[u8]) -> Head {
    match unit.first().map(|header| header & 0x1F) {
        Some(wire_const::T_MID_FRAME) => match crate::inbound::frame_head_in_place(rules, unit) {
            Ok((head, payload_at)) => Head::Frame(head, payload_at),
            Err(error) if error.is_chain_refusal() => Head::Refused(Refused::FrameExt, None),
            Err(error) => Head::Refused(Refused::FrameHead, Some(error)),
        },
        #[cfg(feature = "reassembly")]
        Some(wire_const::T_MID_FRAGMENT) => {
            match crate::inbound::fragment_head_in_place(rules, unit) {
                Ok((head, payload_at)) => Head::Fragment(head, payload_at),
                Err(error) if error.is_chain_refusal() => Head::Refused(Refused::FragmentExt, None),
                Err(error) => Head::Refused(Refused::FragmentHead, Some(error)),
            }
        }
        _ => Head::Control,
    }
}

/// [`read_head`] as a link's receive reads it: the head of its traffic where the receive is, and
/// any other by the one body both receives read by.
#[cfg(feature = "session-unicast")]
#[inline(always)]
pub(crate) fn read_link_head(rules: crate::ext_admit::ChainRules, unit: &[u8]) -> Head {
    #[cfg(wz_group_walk)]
    if let Some((head, payload_at)) = crate::inbound::bare_frame_head(unit) {
        return Head::Frame(head, payload_at);
    }
    read_head(rules, unit)
}

/// Where a walk of a datagram stopped before its end ([`walk_units`]): the message to read next,
/// as its offset in the datagram; where its next record starts, as an offset in that message,
/// when the walk stopped inside a `Frame`; and what the read of that message answered, when it
/// stopped there and not before it.
pub(crate) type UnitsStop<P> = (usize, Option<usize>, Option<P>);

/// Walk `datagram`'s transport messages one after the other where it lies, `read` reading each: it
/// is handed the rest of the datagram from the message, and where the next record of a `Frame` an
/// earlier read stopped in starts, and answers what it made of the message, how many bytes of the
/// datagram the message was, and whether it stopped inside it before a record. A message that reads
/// to the end of its unit, or whose extent is unknown, answers the rest or nothing, and the walk
/// ends there.
///
/// `from` is where an earlier walk of the same datagram stopped. With `may_stop` (a receive that
/// keeps its datagram) the host is asked before each message after the first whether it takes
/// another. A datagram that holds no message is read by doing nothing, as both upstreams read one
/// until none is left (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `while (_z_zbuf_len(&zbuf) > 0) {`, `io/zenoh-transport/src/unicast/universal/rx.rs` @
/// `while !batch.is_empty() {`). Answers what the first message read came to and where the walk
/// stopped, `None` where it went to the end.
// Inlined into each receive, so a message is read by a direct call and a link's walk is the loop
// its dispatch wrote before the group shared it.
#[inline]
pub(crate) fn walk_units<F: EventSink + ?Sized, P: Copy>(
    datagram: &[u8],
    from: Option<(usize, Option<usize>)>,
    may_stop: bool,
    on_event: &mut F,
    mut read: impl FnMut(&[u8], Option<usize>, &mut F) -> (P, usize, bool),
) -> (Option<P>, Option<UnitsStop<P>>) {
    let mut at = from.map_or(0, |(unit, _)| unit);
    let mut next_record = from.and_then(|(_, record)| record);
    let mut first = None;
    while let Some(rest) = datagram.get(at..).filter(|rest| !rest.is_empty()) {
        let (read_by, used, stopped) = read(rest, next_record.take(), &mut *on_event);
        first.get_or_insert(read_by);
        if stopped {
            // A walk that left a Query for its host after a `Frame`'s last record goes on at what
            // follows the `Frame`: read again from there, it would tell of an empty one.
            let over = used != 0
                && rest
                    .get(used..)
                    .and_then(|left| left.first())
                    .is_none_or(|header| crate::network_message::is_transport_mid(header & 0x1F));
            let stop = if over {
                (at.saturating_add(used), None, None)
            } else {
                (at, Some(used), Some(read_by))
            };
            return (first, Some(stop));
        }
        if used == 0 {
            break;
        }
        at = at.saturating_add(used);
        if at < datagram.len() {
            if may_stop && !on_event.takes_another() {
                return (first, Some((at, None, None)));
            }
            on_event.goes_on(None);
        }
    }
    (first, None)
}
