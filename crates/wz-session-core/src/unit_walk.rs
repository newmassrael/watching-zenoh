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

/// Whether the first record of the message at the front of `ahead`, or the one its offset `record`
/// names, where a walk stopped inside it, is an end and no more
/// ([`crate::network_message::ends_an_ask`]). A look alone, which judges nothing: no message but a
/// `Frame`, or the bare records of a lean batch, has one.
#[cold]
pub(crate) fn begins_with_end(ahead: &[u8], record: Option<usize>) -> bool {
    let at = match (record, ahead.first().map(|header| header & 0x1F)) {
        (Some(at), _) => at,
        (None, Some(wire_const::T_MID_FRAME)) => {
            match crate::inbound::frame_head_in_place(crate::ext_admit::ChainRules::PICO, ahead) {
                Ok((_, payload_at)) => payload_at,
                Err(_) => return false,
            }
        }
        (None, _) => 0,
    };
    ahead
        .get(at..)
        .is_some_and(crate::network_message::ends_an_ask)
}

/// Walk `datagram`'s transport messages one after the other where it lies, `read` reading each: it
/// is handed the rest of the datagram from the message, and where the next record of a `Frame` an
/// earlier read stopped in starts, and answers what it made of the message, how many bytes of the
/// datagram the message was, and whether it stopped inside it before a record. A message that reads
/// to the end of its unit, or whose extent is unknown, answers the rest or nothing, and the walk
/// ends there.
///
/// `from` is where an earlier walk of the same datagram stopped. With `may_stop` (a receive that
/// keeps its datagram) the host is asked before each message after the first whether it takes
/// another, and one whose read is over is read those that begin with an end where it takes these
/// ([`EventSink::takes_ends`]). A datagram that holds no message is read by doing nothing, as both
/// upstreams read one until none is left (`vendor/zenoh-pico/src/transport/unicast/read.c` @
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
            if may_stop
                && !crate::driver_loop::takes_next(&mut *on_event, || {
                    datagram
                        .get(at..)
                        .is_some_and(|ahead| begins_with_end(ahead, None))
                })
            {
                return (first, Some((at, None, None)));
            }
            on_event.goes_on(None);
        }
    }
    (first, None)
}

#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    feature = "rx-push",
    feature = "codec-declare",
    feature = "rx-control",
    feature = "codec-response-final",
    feature = "rx-response"
))]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use wz_codecs::wire_const::{
        D_MID_FINAL, FLAG_N_DECLARE_I, FLAG_T_Z, N_MID_DECLARE, N_MID_RESPONSE_FINAL,
        T_MID_KEEP_ALIVE,
    };

    const FINAL: [u8; 2] = [N_MID_RESPONSE_FINAL, 5];
    const DECLARE_FINAL: [u8; 3] = [N_MID_DECLARE | FLAG_N_DECLARE_I, 7, D_MID_FINAL];

    fn put() -> Vec<u8> {
        crate::push_build::build_push_literal("demo/put", b"v")
            .expect("a literal put")
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec()
    }

    fn frame(records: &[&[u8]]) -> Vec<u8> {
        [&[wire_const::T_MID_FRAME, 1][..], &records.concat()].concat()
    }

    /// A message begins with an end where its first record is one, whatever its head says beside its
    /// number, or where the record a walk stopped before is one; a value, a KeepAlive and nothing do
    /// not. Turned red by a look that reads the head's extensions for a record, or that reads the first
    /// record where the walk stopped behind it.
    #[test]
    fn a_message_begins_with_an_end_where_its_next_record_is_one() {
        for end in [&FINAL[..], &DECLARE_FINAL] {
            assert!(begins_with_end(&frame(&[end, &put()]), None), "{end:?}");
            assert!(begins_with_end(end, None), "of a lean batch");
            // The QoS of the frame, an integer extension of its chain and the last.
            let mut said = frame(&[end]);
            said[0] |= FLAG_T_Z;
            said.splice(2..2, [0x31, 5]);
            assert!(begins_with_end(&said, None), "behind its extensions");
        }
        let put_first = frame(&[&put(), &FINAL]);
        assert!(!begins_with_end(&put_first, None));
        assert!(begins_with_end(&put_first, Some(2 + put().len())));
        assert!(!begins_with_end(&frame(&[&FINAL, &put()]), Some(4)));
        assert!(!begins_with_end(&[T_MID_KEEP_ALIVE], None));
        assert!(!begins_with_end(&frame(&[]), None));
        assert!(!begins_with_end(&[], None));
    }

    /// A Declare is an end by its body, whatever stands ahead of it: no Interest, one numbered past a
    /// byte, and extensions of each encoding. One of another body is none, though its number and an
    /// extension's bytes are an end's, nor is one cut anywhere. Turned red by a look that takes for the
    /// body what an extension carries, or that steps over one short.
    #[test]
    fn a_declare_is_an_end_by_its_body_behind_all_it_says_ahead() {
        use crate::ext_header::{EXT_ENC_Z64, EXT_ENC_ZBUF, EXT_FLAG_Z};
        use wz_codecs::wire_const::{D_MID_SUBSCRIBER, FLAG_N_Z};
        let chain = [
            EXT_FLAG_Z | EXT_ENC_Z64 | 1,
            0x9a,
            D_MID_FINAL,
            EXT_FLAG_Z | 2,
            EXT_ENC_ZBUF | 3,
            2,
            D_MID_FINAL,
            D_MID_FINAL,
        ];
        let numbered = [N_MID_DECLARE | FLAG_N_DECLARE_I, 0x9a, D_MID_FINAL];
        let extended = [&[N_MID_DECLARE | FLAG_N_Z][..], &chain].concat();
        let both = [&[numbered[0] | FLAG_N_Z][..], &numbered[1..], &chain].concat();
        for head in [&[N_MID_DECLARE][..], &numbered, &extended, &both] {
            let end = [head, &[D_MID_FINAL]].concat();
            assert!(begins_with_end(&end, None), "{end:?}");
            let other = [head, &[D_MID_SUBSCRIBER, D_MID_FINAL, D_MID_FINAL]].concat();
            assert!(!begins_with_end(&other, None), "{other:?}");
            assert!(!begins_with_end(head, None), "{head:?} and no body");
        }
        assert!(!begins_with_end(&both[..5], None), "cut in its chain");
    }

    /// A batch walked for its ends is read message by message for as long as each begins with one. The
    /// CONTROL is a host handed all. Turned red by a walk that asks its host alone between two messages.
    #[test]
    fn a_walk_for_ends_alone_reads_no_message_that_begins_with_a_value() {
        struct Ends(bool);
        impl EventSink for Ends {
            fn event(&mut self, _event: crate::driver_loop::IterationEvent<'_, '_>) {}
            fn takes_ends(&mut self) -> bool {
                self.0
            }
            fn ends_alone(&self) -> bool {
                self.0
            }
            fn takes_units(&mut self, _begun: bool) {}
        }
        let (ends, puts) = (frame(&[&FINAL]), frame(&[&put()]));
        let batch = [&ends[..], &ends, &puts].concat();
        for (alone, stop, messages) in [(true, Some(2 * ends.len()), 2), (false, None, 3)] {
            let mut read = 0;
            let (_, stopped) = walk_units(
                &batch,
                None,
                true,
                &mut Ends(alone),
                |rest: &[u8], _: Option<usize>, _: &mut Ends| {
                    read += 1;
                    let len = if rest.starts_with(&ends) {
                        ends.len()
                    } else {
                        rest.len()
                    };
                    ((), len, false)
                },
            );
            assert_eq!((stopped.map(|(at, ..)| at), read), (stop, messages));
        }
    }
}
