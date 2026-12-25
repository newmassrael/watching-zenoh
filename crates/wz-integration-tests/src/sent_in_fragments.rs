// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How long each message was that a session sent in fragments, read off the bytes of its stream by
//! this repository's codec. The length is what the receiver's limit is of: the bytes the fragments
//! carry between them, which are the network message as it is encoded.

use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};

use crate::stated_on_the_wire::batches_of;

/// The length of each message `stream` sent in fragments, in its order: the messages of one
/// channel, whose fragments follow one another. One whose last fragment has not come is left out.
///
/// Panics on bytes that are no message.
pub fn lengths_of(stream: &[u8]) -> Vec<usize> {
    let mut lengths = Vec::new();
    let mut length = 0;
    for batch in batches_of(stream) {
        let mut rest = batch;
        while !rest.is_empty() {
            let (message, read) = parse_inbound_consuming(rest)
                .unwrap_or_else(|why| panic!("{rest:02x?} is no transport message: {why:?}"));
            if let InboundFrame::Fragment { more, payload, .. } = message {
                length += payload.len();
                if !more {
                    lengths.push(std::mem::take(&mut length));
                }
            }
            rest = &rest[read..];
        }
    }
    lengths
}

#[cfg(test)]
mod tests {
    use super::lengths_of;

    /// A fragment of the reliable channel numbered `sn`, in a batch of its own.
    fn fragment(more: bool, sn: u8, carried: &[u8]) -> Vec<u8> {
        let header = 0x26 | if more { 0x40 } else { 0 };
        let length = 2 + u8::try_from(carried.len()).expect("a short fragment");
        [&[length, 0, header, sn], carried].concat()
    }

    #[test]
    fn a_messages_length_is_what_its_fragments_carry() {
        let stream = [
            fragment(true, 1, &[0; 5]),
            fragment(true, 2, &[0; 5]),
            fragment(false, 3, &[0; 2]),
            fragment(true, 4, &[0; 5]),
            fragment(false, 5, &[0; 1]),
        ];
        assert_eq!(lengths_of(&stream.concat()), [12, 6]);
    }

    #[test]
    fn a_message_whose_last_fragment_has_not_come_is_left_out() {
        let first = fragment(true, 1, &[0; 5]);
        let last = fragment(false, 2, &[0; 5]);
        assert!(lengths_of(&first).is_empty());
        let all = [&first[..], &last].concat();
        assert!(lengths_of(&all[..all.len() - 1]).is_empty());
    }

    #[test]
    fn what_is_sent_whole_is_none_of_them() {
        // A keepalive alone in its batch, before a fragment.
        let stream = [&[1, 0, 0x04][..], &fragment(false, 1, &[0; 3])].concat();
        assert_eq!(lengths_of(&stream), [3]);
    }

    #[test]
    #[should_panic(expected = "is no transport message")]
    fn bytes_that_are_no_message_are_told() {
        lengths_of(&[2, 0, 0x26, 0x80]);
    }
}
