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

/// Whether the record at `at` of `message` is a Request of a `Frame` that `on_event` has handed
/// apart (`EventSink::hands_requests_apart`): what a walk of a `Frame` stops before to return, and
/// the read that goes on there lends (`driver_loop::walk_turn`).
#[inline(always)]
fn request_apart<F: EventSink + ?Sized>(message: &[u8], at: usize, on_event: &F) -> bool {
    #[cfg(all(feature = "codec-request", feature = "rx-request"))]
    {
        let id = |at: usize| message.get(at).map(|header| header & 0x1F);
        on_event.hands_requests_apart()
            && id(0) == Some(wire_const::T_MID_FRAME)
            && id(at) == Some(wire_const::N_MID_REQUEST)
    }
    #[cfg(not(all(feature = "codec-request", feature = "rx-request")))]
    {
        let _ = (message, at, on_event);
        false
    }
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
/// A read of a `Frame` that stopped before a Request handed apart (`EventSink::hands_requests_apart`)
/// is made again from that Request once its frames have returned: it lends the Request, and stops
/// behind it where a record follows, which the next read goes on from. A receive that keeps its
/// datagram asks the host first whether it takes the record, and of a Request whether it leaves it.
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
        let record = next_record.take();
        // The read that goes on at a Request handed apart lends that one record.
        let lends = record.is_some_and(|at| request_apart(rest, at, on_event));
        if lends && may_stop && !(on_event.takes_another() && !on_event.leaves_request()) {
            // The frame's records end before the Request its datagram is kept at.
            on_event.end_records();
            return (first, Some((at, record, None)));
        }
        let (read_by, used, stopped) = read(rest, record, &mut *on_event);
        first.get_or_insert(read_by);
        if stopped {
            if !lends && !request_apart(rest, used, on_event) {
                return (first, Some((at, Some(used), Some(read_by))));
            }
            // A Request there is asked of the host as the next read comes to it.
            if lends && may_stop && !on_event.takes_another() {
                return (first, Some((at, Some(used), None)));
            }
            next_record = Some(used);
            continue;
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

#[cfg(all(test, feature = "codec-request", feature = "rx-request"))]
mod tests {
    use super::walk_units;
    use crate::driver_loop::{EventSink, IterationEvent};
    use alloc::vec::Vec;
    use wz_codecs::wire_const::{N_MID_PUSH, N_MID_REQUEST, T_MID_FRAME};

    /// A host that hands Requests apart while `apart`, leaves one while `leaves`, takes another
    /// record while `takes` is not run out, and counts the ends of its records it is told.
    struct Host {
        apart: bool,
        leaves: bool,
        takes: usize,
        ended: usize,
    }

    impl EventSink for Host {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {}

        fn takes_another(&mut self) -> bool {
            let takes = self.takes > 0;
            self.takes = self.takes.saturating_sub(1);
            takes
        }

        fn leaves_request(&mut self) -> bool {
            self.leaves
        }

        fn hands_requests_apart(&self) -> bool {
            self.apart
        }

        fn end_records(&mut self) {
            self.ended += 1;
        }

        // A test hand: each unit is a take of its own.
        fn runs_on(&mut self) -> bool {
            false
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    /// Where the Request and the Push after it lie in [`FRAME`].
    const REQUEST_AT: usize = 2;
    const PUSH_AT: usize = 4;
    /// A `Frame`'s head, a Request's two bytes and a Push's one, as far as the walk reads them.
    const FRAME: [u8; 5] = [T_MID_FRAME, 0, N_MID_REQUEST, 0, N_MID_PUSH];

    /// [`FRAME`] walked from `from` into `host` by a read that stops before the Request, then
    /// behind it, then reads to the end: where each read began, and where the walk stopped.
    fn walked(
        from: Option<(usize, Option<usize>)>,
        may_stop: bool,
        host: &mut Host,
    ) -> (Vec<Option<usize>>, Option<super::UnitsStop<u8>>) {
        let mut reads = Vec::new();
        let read = |message: &[u8], record: Option<usize>, _host: &mut Host| {
            reads.push(record);
            match record {
                None => (0u8, REQUEST_AT, true),
                Some(REQUEST_AT) => (1, PUSH_AT, true),
                Some(_) => (2, message.len(), false),
            }
        };
        let (_, stop) = walk_units(&FRAME, from, may_stop, host, read);
        (reads, stop)
    }

    fn host() -> Host {
        Host {
            apart: true,
            leaves: false,
            takes: usize::MAX,
            ended: 0,
        }
    }

    /// The read goes on at a Request handed apart and behind it. Turned red by a walk that ends at
    /// the stop before a Request.
    #[test]
    fn a_frame_is_read_on_at_a_request_handed_apart_and_behind_it() {
        for may_stop in [true, false] {
            let (reads, stop) = walked(None, may_stop, &mut host());
            assert_eq!(reads, [None, Some(REQUEST_AT), Some(PUSH_AT)]);
            assert_eq!(stop, None, "may_stop: {may_stop}");
        }
    }

    /// A kept datagram stays at a Request its host leaves, the frame's records ended and the
    /// Request read by nothing, on the walk that comes to it and on the one that goes on there; a
    /// datagram that is not kept is read on whatever the host leaves. Turned red by a walk that
    /// asks nothing of a Request it goes on at.
    #[test]
    fn a_kept_datagram_stays_at_the_request_its_host_leaves() {
        let kept_at = Some((0, Some(REQUEST_AT), None));
        for (from, before) in [
            (None, Vec::from([None])),
            (Some((0, Some(REQUEST_AT))), Vec::new()),
        ] {
            let mut host = Host {
                leaves: true,
                ..host()
            };
            assert_eq!(walked(from, true, &mut host), (before, kept_at));
            assert_eq!(host.ended, 1);
        }
        let mut host = Host {
            leaves: true,
            ..host()
        };
        assert_eq!(walked(None, false, &mut host).1, None);
    }

    /// A kept datagram stops behind the lent Request where its host takes no other record: the one
    /// answer the host had was asked of the Request. Turned red by a walk that goes on behind a
    /// Request unasked.
    #[test]
    fn a_kept_datagram_stops_behind_a_request_its_host_had_the_last_room_for() {
        let mut host = Host { takes: 1, ..host() };
        assert_eq!(
            walked(None, true, &mut host),
            (
                Vec::from([None, Some(REQUEST_AT)]),
                Some((0, Some(PUSH_AT), None))
            )
        );
    }

    /// A stop is the walk's own where the host hands no Request apart, and it carries what the
    /// read answered. Turned red by a walk that reads on at any stop.
    #[test]
    fn a_stop_stands_where_the_host_hands_no_request_apart() {
        let mut host = Host {
            apart: false,
            ..host()
        };
        assert_eq!(
            walked(None, true, &mut host),
            (Vec::from([None]), Some((0, Some(REQUEST_AT), Some(0))))
        );
    }
}
