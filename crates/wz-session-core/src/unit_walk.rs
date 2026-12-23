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

/// Whether a record of a `Frame` begins at `at` of `message`: a byte there that names no
/// transport message, which begins where a `Frame`'s records end.
fn record_at(message: &[u8], at: usize) -> bool {
    message
        .get(at)
        .is_some_and(|header| !crate::network_message::is_transport_mid(header & 0x1F))
}

/// Where a walk of a datagram stopped before its end ([`walk_units`]): the message to read next,
/// as its offset in the datagram; where its next record starts, as an offset in that message,
/// when the walk stopped inside a `Frame`; and what the read of that message answered, when it
/// stopped there and not before it.
pub(crate) type UnitsStop<P> = (usize, Option<usize>, Option<P>);

/// What reads the transport messages of a datagram ([`walk_units`]): each message, and a Request
/// the walk of a `Frame` stopped before for its receive to lend apart
/// (`EventSink::hands_requests_apart`). A closure reads messages and lends none.
pub(crate) trait UnitReader<F: ?Sized, P> {
    /// Read the message at the front of `message` (the rest of the datagram from it), from
    /// `record`, where the next record of a `Frame` an earlier walk stopped in starts: what it
    /// made of the message, how many bytes of the datagram the message was, and whether it
    /// stopped inside it before a record.
    fn read(&mut self, message: &[u8], record: Option<usize>, on_event: &mut F)
        -> (P, usize, bool);

    /// Lend the Request at `record_at` of `message`, which its read stopped before, where the host
    /// takes it now: how far into `message` the read went once it was lent. `None` where it is
    /// no Request, or is left where it lies, and the read's stop stands. Defaults to `None`.
    fn lend_request(
        &mut self,
        _message: &[u8],
        _record_at: usize,
        _on_event: &mut F,
    ) -> Option<usize> {
        None
    }
}

impl<F: ?Sized, P, C: FnMut(&[u8], Option<usize>, &mut F) -> (P, usize, bool)> UnitReader<F, P>
    for C
{
    #[inline(always)]
    fn read(
        &mut self,
        message: &[u8],
        record: Option<usize>,
        on_event: &mut F,
    ) -> (P, usize, bool) {
        self(message, record, on_event)
    }
}

/// Walk `datagram`'s transport messages one after the other where it lies, `units` reading
/// each ([`UnitReader::read`]). A message that reads to the end of its unit, or whose extent is
/// unknown, answers the rest or nothing, and the walk ends there. Where the read of a message
/// stopped before a Request its receive lends apart ([`UnitReader::lend_request`]), the Request
/// is lent once the read's frames have returned, and the walk goes on after it: in the same
/// `Frame` where a record follows it, the host asked first whether it takes another, or at the
/// transport message that follows.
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
    mut units: impl UnitReader<F, P>,
) -> (Option<P>, Option<UnitsStop<P>>) {
    let mut at = from.map_or(0, |(unit, _)| unit);
    let mut next_record = from.and_then(|(_, record)| record);
    let mut first = None;
    while let Some(rest) = datagram.get(at..).filter(|rest| !rest.is_empty()) {
        let (read_by, mut used, stopped) = units.read(rest, next_record.take(), &mut *on_event);
        first.get_or_insert(read_by);
        if stopped {
            let Some(read) = units.lend_request(rest, used, &mut *on_event) else {
                return (first, Some((at, Some(used), Some(read_by))));
            };
            if record_at(rest, read) {
                if may_stop && !on_event.takes_another() {
                    return (first, Some((at, Some(read), None)));
                }
                next_record = Some(read);
                continue;
            }
            used = read;
        }
        if used == 0 {
            break;
        }
        at = at.saturating_add(used);
        if at < datagram.len() && may_stop && !on_event.takes_another() {
            return (first, Some((at, None, None)));
        }
    }
    (first, None)
}
