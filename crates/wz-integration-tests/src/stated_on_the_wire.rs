// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session states of itself as it opens, read off the bytes it sent by this repository's
//! codec: the values its Init, its Open and its Join carry, each under the item of the conformance
//! suite's PICS proforma that asks for it (`conformance/suite/pics.toml`, `stated_in`).
//!
//! A message that leaves its sizes out states the protocol's defaults, and is read as that.

use std::collections::BTreeMap;
use std::fmt;

use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::multicast_params::unpack_res_cbyte;
use wz_session_core::peer_init_caps::PeerInitCaps;

/// Each value a session stated, by the PICS item that asks for it and the message that carried it.
pub type Stated = BTreeMap<(&'static str, &'static str), String>;

/// What an answer lets a session state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allowed {
    /// The value and no other.
    Exactly(String),
    /// The value, or less of it that is not nothing: a size the session is configured with, which
    /// the link it is on may lower.
    AtMost(u64),
}

impl Allowed {
    /// Whether a session may state `said`.
    pub fn takes(&self, said: &str) -> bool {
        match self {
            Self::Exactly(value) => said == value,
            Self::AtMost(most) => said
                .parse::<u64>()
                .is_ok_and(|said| (1..=*most).contains(&said)),
        }
    }
}

impl fmt::Display for Allowed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exactly(value) => write!(f, "{value}"),
            Self::AtMost(most) => write!(f, "at most {most}"),
        }
    }
}

/// The bits of a sequence number of the resolution whose code is `code`.
fn bits(code: u8) -> u32 {
    8 << code
}

/// The resolutions and the batch size of `message`, as sent; a pair it leaves out is `unsized_as`.
fn sizes(
    stated: &mut Stated,
    message: &'static str,
    batch_item: &'static str,
    sent: Option<(u8, u16)>,
    unsized_as: PeerInitCaps,
) {
    let (frame, request, batch) = match sent {
        Some((resolutions, batch)) => {
            let (frame, request) = unpack_res_cbyte(resolutions);
            (frame, request, batch)
        }
        None => (
            unsized_as.seq_num_res,
            unsized_as.req_id_res,
            unsized_as.batch_size,
        ),
    };
    stated.insert(("T-FSN-RES", message), bits(frame).to_string());
    stated.insert(("T-RID-RES", message), bits(request).to_string());
    stated.insert((batch_item, message), batch.to_string());
}

/// Adds what the messages of `batch`, one after the other, state of the session that sent them. A
/// batch of another message is none of a session that opens, and ends the reading.
///
/// Panics on bytes that are no message.
pub fn read_batch(batch: &[u8], stated: &mut Stated) {
    let mut rest = batch;
    while !rest.is_empty() {
        let (message, read) = parse_inbound_consuming(rest)
            .unwrap_or_else(|why| panic!("{rest:02x?} is no transport message: {why:?}"));
        match message {
            InboundFrame::Init { body, .. } => {
                stated.insert(("T-VERSION", "Init"), body.version.to_string());
                let sent = body.s.map(|sizes| (sizes.sn_res, sizes.batch_size));
                let unsized_as = PeerInitCaps::from_init_body(None);
                sizes(stated, "Init", "T-BATCH-UNICAST", sent, unsized_as);
            }
            InboundFrame::Open { body, .. } => {
                stated.insert(("T-LEASE", "Open"), body.lease.to_string());
            }
            InboundFrame::Join { body, .. } => {
                stated.insert(("T-VERSION", "Join"), body.version.to_string());
                let sent = body.s.map(|sizes| (sizes.sn_res, sizes.batch_size));
                let unsized_as = PeerInitCaps::from_join_body(None);
                sizes(stated, "Join", "T-BATCH-MCAST", sent, unsized_as);
                stated.insert(("T-LEASE", "Join"), body.lease.to_string());
            }
            _ => return,
        }
        rest = &rest[read..];
    }
}

/// The batches of a stream, each behind its length in two bytes, the low one first. A batch the
/// stream has not all of yet is left out.
pub fn batches_of(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = stream;
    std::iter::from_fn(move || {
        let (length, after) = rest.split_first_chunk::<2>()?;
        let (batch, after) = after.split_at_checked(usize::from(u16::from_le_bytes(*length)))?;
        rest = after;
        Some(batch)
    })
}

/// What the start of a stream states.
pub fn read_stream(stream: &[u8]) -> Stated {
    let mut stated = Stated::new();
    batches_of(stream).for_each(|batch| read_batch(batch, &mut stated));
    stated
}

#[cfg(test)]
mod tests {
    use super::{read_batch, read_stream, Allowed, Stated};

    /// A client of protocol 9 whose id is one byte: an InitSyn's body up to its sizes, after the
    /// header.
    const NAMED: [u8; 3] = [0x09, 0x02, 0x01];

    fn stated(of: &[(&'static str, &'static str, &str)]) -> Stated {
        let each = of.iter();
        each.map(|(item, message, value)| ((*item, *message), (*value).to_owned()))
            .collect()
    }

    fn batch_of(parts: &[&[u8]]) -> Stated {
        let mut stated = Stated::new();
        read_batch(&parts.concat(), &mut stated);
        stated
    }

    #[test]
    fn a_value_is_stated_as_answered() {
        let of = Allowed::Exactly("2048".into());
        assert!(of.takes("2048"));
        assert!(!of.takes("2047"));
        assert!(!of.takes("nothing"));
        assert_eq!(of.to_string(), "2048");
    }

    #[test]
    fn a_ceiling_is_stated_or_lowered_and_not_to_nothing() {
        let of = Allowed::AtMost(65535);
        assert!(of.takes("65535"));
        assert!(of.takes("65480"));
        assert!(of.takes("1"));
        assert!(!of.takes("65536"));
        assert!(!of.takes("0"));
        assert!(!of.takes("nothing"));
        assert_eq!(of.to_string(), "at most 65535");
    }

    #[test]
    fn an_init_states_the_sizes_it_sends() {
        // The frame's resolution 1 (16 bits), the request's 2 (32 bits), and a batch of 2048.
        let said = batch_of(&[&[0x41], &NAMED, &[0x09, 0x00, 0x08]]);
        let held = stated(&[
            ("T-VERSION", "Init", "9"),
            ("T-FSN-RES", "Init", "16"),
            ("T-RID-RES", "Init", "32"),
            ("T-BATCH-UNICAST", "Init", "2048"),
        ]);
        assert_eq!(said, held);
    }

    #[test]
    fn an_init_without_sizes_states_the_defaults_of_a_link() {
        let said = batch_of(&[&[0x01], &NAMED]);
        let held = stated(&[
            ("T-VERSION", "Init", "9"),
            ("T-FSN-RES", "Init", "32"),
            ("T-RID-RES", "Init", "32"),
            ("T-BATCH-UNICAST", "Init", "65535"),
        ]);
        assert_eq!(said, held);
    }

    #[test]
    fn an_init_that_sends_a_batch_of_nothing_states_nothing_wider() {
        let said = batch_of(&[&[0x41], &NAMED, &[0x0a, 0x00, 0x00]]);
        assert_eq!(said[&("T-BATCH-UNICAST", "Init")], "0");
    }

    #[test]
    fn an_open_states_its_lease_in_milliseconds_in_either_unit() {
        // In seconds, then in milliseconds; the initial number 0 and no cookie.
        for open in [
            &[0x42, 0x0a, 0x00, 0x00][..],
            &[0x02, 0x90, 0x4e, 0x00, 0x00],
        ] {
            assert_eq!(batch_of(&[open]), stated(&[("T-LEASE", "Open", "10000")]));
        }
    }

    #[test]
    fn a_join_without_sizes_states_the_defaults_of_a_group() {
        let said = batch_of(&[&[0x27], &NAMED, &[0x0a, 0x00, 0x00]]);
        let held = stated(&[
            ("T-VERSION", "Join", "9"),
            ("T-FSN-RES", "Join", "32"),
            ("T-RID-RES", "Join", "32"),
            ("T-BATCH-MCAST", "Join", "8192"),
            ("T-LEASE", "Join", "10000"),
        ]);
        assert_eq!(said, held);
    }

    #[test]
    fn a_stream_is_read_batch_by_batch_as_far_as_it_has_come() {
        let init = [&[0x07, 0x00, 0x41][..], &NAMED, &[0x0a, 0x00, 0x08]].concat();
        let open = [0x04, 0x00, 0x42, 0x0a, 0x00, 0x00];
        let all = [&init[..], &open].concat();
        assert_eq!(read_stream(&all).len(), 5);
        assert_eq!(read_stream(&all)[&("T-LEASE", "Open")], "10000");
        assert_eq!(read_stream(&all[..all.len() - 1]).len(), 4);
        assert_eq!(read_stream(&init[..1]), Stated::new());
    }

    #[test]
    #[should_panic(expected = "is no transport message")]
    fn bytes_that_are_no_message_are_told() {
        batch_of(&[&[0x41, 0x09]]);
    }
}
