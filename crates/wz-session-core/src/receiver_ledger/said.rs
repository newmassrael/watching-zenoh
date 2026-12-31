// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a receiver and a sender say of the account between them: one extension of wz's own, a byte
//! bundle, not mandatory, whose content is of the message that carries it.
//!
//! | message | what the bundle holds |
//! |---|---|
//! | InitSyn, and the InitAck that answers one that held it | the window its sender lets the peer write at once |
//! | a group's JOIN | that window, and how many frames its sender has written |
//! | KeepAlive of a link | a [`Report`]: what was passed, the window past it, and what was taken or lost |
//! | KeepAlive of a group | for each sender reported on, the length of its zid, its zid, and a report |
//!
//! Each number is a VLE of 32 bits at most. Bytes behind those a message is defined to hold are read
//! past, but for a group's report, whose length says how many senders it is of.
//!
//! An end that said no window is told none and counted by none: the account is of a link whose two ends
//! said it, so a peer that does not know the extension is never sent it outside the one InitSyn or JOIN,
//! where it reads past it. zenoh 1.10.2 does so for any entry that is not mandatory
//! (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`), and so does zenoh-pico
//! (`vendor/zenoh-pico/src/protocol/codec/transport.c` @
//! `} else if (_Z_MSG_EXT_IS_MANDATORY(extension->_header)) {`).

use wz_codecs::vle::{decode_zint, zint_len};

use crate::ext_header::{establishment_ext_id, EXT_ENC_ZBUF};
use crate::handshake_sieve::last_said;
use crate::session_zid::{SessionZid, ZID_MAX};
use crate::tx_buf::{over_slice, Layout};

/// The entry's header: its id, the byte bundle's encoding, and no mandatory bit.
pub const CREDIT_EXT_HEADER: u8 = establishment_ext_id::CREDIT | EXT_ENC_ZBUF;

/// The most bytes of one number.
const NUMBER_BYTES: usize = zint_len(u32::MAX as u64);

/// The most bytes a report takes.
pub const REPORT_BYTES: usize = 3 * NUMBER_BYTES;

/// The most bytes a group's report takes for one sender.
pub const MEMBER_BYTES: usize = 1 + ZID_MAX + REPORT_BYTES;

/// What a receiver says of how far a sender may write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// How far it has passed.
    pub passed: u32,
    /// How much past that it lets the sender write.
    pub window: u32,
    /// Of a stream's sender the messages its program took, of another's the frames it lost.
    pub took: u32,
}

impl Report {
    /// The numbers in the order they are said.
    const fn numbers(self) -> [u32; 3] {
        [self.passed, self.window, self.took]
    }
}

/// The content of one entry, as it is written.
#[derive(Clone, Copy, Debug)]
pub struct Said {
    bytes: [u8; REPORT_BYTES],
    len: u8,
}

impl Said {
    fn numbers(numbers: &[u32]) -> Self {
        let mut bytes = [0; REPORT_BYTES];
        // No message holds more numbers than a report, so they fit.
        let len = over_slice(&mut bytes, |out| {
            put(out, numbers);
            Ok(())
        });
        Self {
            bytes,
            len: len.unwrap_or(0) as u8,
        }
    }

    /// What an Init says: the first `window`.
    pub fn first(window: u32) -> Self {
        Self::numbers(&[window])
    }

    /// What a JOIN says: the first `window`, and how many frames its sender has `written`.
    pub fn joined(window: u32, written: u32) -> Self {
        Self::numbers(&[window, written])
    }

    /// What the KeepAlive of a link says.
    pub fn report(report: Report) -> Self {
        Self::numbers(&report.numbers())
    }

    /// The content.
    pub fn as_slice(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

/// `numbers` next, each a VLE.
fn put(out: &mut Layout<'_>, numbers: &[u32]) {
    for number in numbers {
        out.vle(u64::from(*number));
    }
}

/// The first number of `body`, and what lies behind it.
fn number(body: &[u8]) -> Option<(u32, &[u8])> {
    let (value, used) = decode_zint(body)?;
    Some((u32::try_from(value).ok()?, body.get(used..)?))
}

/// The report at the front of `body`, and what lies behind it.
fn report(body: &[u8]) -> Option<(Report, &[u8])> {
    let (passed, body) = number(body)?;
    let (window, body) = number(body)?;
    let (took, body) = number(body)?;
    Some((
        Report {
            passed,
            window,
            took,
        },
        body,
    ))
}

/// The content of the entry in the extension chain of `message` whose first header lies at `at`: the last
/// of its identity, as a chain's other entries are read.
pub fn content(message: &[u8], at: usize) -> Option<&[u8]> {
    last_said(message, at, CREDIT_EXT_HEADER)
}

/// The window an Init's `content` says.
pub fn first(content: &[u8]) -> Option<u32> {
    number(content).map(|(window, _)| window)
}

/// The window a JOIN's `content` says, and how many frames its sender has written.
pub fn joined(content: &[u8]) -> Option<(u32, u32)> {
    let (window, body) = number(content)?;
    let (written, _) = number(body)?;
    Some((window, written))
}

/// What the KeepAlive of a link says in its `content`.
pub fn reported(content: &[u8]) -> Option<Report> {
    report(content).map(|(report, _)| report)
}

/// `said` of the sender `of`, written at the front of `room`, for the KeepAlive of a group: how many bytes
/// it takes, `None` where it does not fit. The bytes before it stand then as they were, and it goes in the
/// next KeepAlive.
pub fn put_member(room: &mut [u8], of: &SessionZid, said: Report) -> Option<usize> {
    let zid = of.as_slice();
    over_slice(room, |out| {
        out.byte(zid.len() as u8);
        out.bytes(zid);
        put(out, &said.numbers());
        Ok(())
    })
    .ok()
}

/// What the KeepAlive of a group says in its `content` of the sender `me`. None where it says nothing of
/// that one, and where any sender before it is not as it is written.
pub fn reported_of(content: &[u8], me: &SessionZid) -> Option<Report> {
    let mut body = content;
    loop {
        let (&len, rest) = body.split_first()?;
        let (zid, rest) = rest.split_at_checked(usize::from(len))?;
        let zid = SessionZid::new(zid).ok()?;
        let (said, rest) = report(rest)?;
        if zid == *me {
            return Some(said);
        }
        body = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_header::EXT_FLAG_Z;
    use std::vec::Vec;

    const REPORT: Report = Report {
        passed: 1_048_576,
        window: 262_144,
        took: 5_000,
    };

    /// An entry of the identity that holds `content`, the last of its chain.
    fn entry(content: &[u8]) -> Vec<u8> {
        [&[CREDIT_EXT_HEADER, content.len() as u8][..], content].concat()
    }

    /// The bytes of each content, and of the KeepAlive a stream's report goes in. Turned red by another
    /// order of the numbers, or by a header with the mandatory bit, for which a peer that knows no such
    /// entry ends the link.
    #[test]
    fn each_message_says_its_own_numbers() {
        assert_eq!(CREDIT_EXT_HEADER, 0x4d);
        assert_eq!(
            entry(Said::first(262_144).as_slice()),
            [0x4d, 0x03, 0x80, 0x80, 0x10]
        );
        assert_eq!(Said::joined(8, 300).as_slice(), [0x08, 0xac, 0x02]);
        let keep_alive = [&[0x84u8][..], &entry(Said::report(REPORT).as_slice())].concat();
        assert_eq!(
            keep_alive,
            [0x84, 0x4d, 0x08, 0x80, 0x80, 0x40, 0x80, 0x80, 0x10, 0x88, 0x27]
        );
        assert_eq!(content(&keep_alive, 1).and_then(reported), Some(REPORT));
        let widest = Report {
            passed: u32::MAX,
            window: u32::MAX,
            took: u32::MAX,
        };
        let said = Said::report(widest);
        assert_eq!(said.as_slice().len(), REPORT_BYTES);
        assert_eq!(reported(said.as_slice()), Some(widest));
    }

    /// The entry is found behind another and before one, the last of two is read, and one of another
    /// encoding on its id is another extension.
    #[test]
    fn the_entry_is_read_wherever_it_lies_in_the_chain() {
        let patch = [0x27, 0x01];
        let on = |bytes: &[u8]| {
            let mut bytes = bytes.to_vec();
            bytes[0] |= EXT_FLAG_Z;
            bytes
        };
        let (eight, nine) = (entry(&[8]), entry(&[9]));
        let read = |chain: &[u8]| content(chain, 0).and_then(first);
        assert_eq!(read(&[&on(&patch)[..], &eight].concat()), Some(8));
        assert_eq!(read(&[&on(&eight)[..], &patch].concat()), Some(8));
        assert_eq!(read(&[&on(&eight)[..], &nine].concat()), Some(9));
        assert_eq!(read(&patch), None);
        assert_eq!(read(&[0x2d, 0x08]), None, "a z64 on its id");
        assert_eq!(read(&[]), None);
        let chain = [&on(&eight)[..], &nine].concat();
        for len in 0..chain.len() {
            assert_eq!(read(&chain[..len]), None, "cut to {len}");
        }
    }

    /// A content cut short, and a number past 32 bits, say nothing; what a later version says behind the
    /// numbers is read past.
    #[test]
    fn a_content_is_read_whole_or_not_at_all() {
        let said = Said::report(REPORT);
        for len in 0..said.as_slice().len() {
            assert_eq!(reported(&said.as_slice()[..len]), None, "cut to {len}");
        }
        assert_eq!(first(&[]), None);
        assert_eq!(first(&[0x80, 0x80, 0x80, 0x80, 0x10]), None, "2^32");
        assert_eq!(joined(&[0x08]), None);
        assert_eq!(joined(&[0x08, 0x05, 0xff]), Some((8, 5)));
        assert_eq!(first(&[0x08, 0x05]), Some(8));
        let later = [said.as_slice(), &[0xff]].concat();
        assert_eq!(reported(&later), Some(REPORT));
    }

    /// A group's report is of each sender by its zid, however long. Turned red by the first report taken
    /// for whoever reads it.
    #[test]
    fn a_group_s_report_is_read_by_the_sender_it_names() {
        let senders = [
            SessionZid::from_array([7]),
            SessionZid::from_array([0xff; ZID_MAX]),
            SessionZid::from_array([7, 7]),
        ];
        let of = |sender: usize| Report {
            took: sender as u32,
            ..REPORT
        };
        let mut room = [0; 3 * MEMBER_BYTES];
        let mut len = 0;
        for (index, sender) in senders.iter().enumerate() {
            len += put_member(&mut room[len..], sender, of(index)).expect("it fits");
        }
        assert_eq!(
            room[..10],
            [1, 7, 0x80, 0x80, 0x40, 0x80, 0x80, 0x10, 0, 16]
        );
        for (index, sender) in senders.iter().enumerate() {
            assert_eq!(reported_of(&room[..len], sender), Some(of(index)));
        }
        let other = SessionZid::from_array([9]);
        assert_eq!(reported_of(&room[..len], &other), None);
        assert_eq!(reported_of(&room[..len - 1], &senders[2]), None, "cut");
        assert_eq!(reported_of(&[0, 1, 1, 1], &senders[0]), None, "no zid");
    }

    /// A report that does not fit what is left of the datagram is not said there, not even in part.
    #[test]
    fn a_report_that_does_not_fit_is_refused() {
        let zid = SessionZid::from_array([7; ZID_MAX]);
        let mut room = [0xee; MEMBER_BYTES];
        let len = put_member(&mut room, &zid, REPORT).expect("it fits");
        assert_eq!(len, 1 + ZID_MAX + 8);
        assert_eq!(put_member(&mut room[..len - 1], &zid, REPORT), None);
        assert_eq!(put_member(&mut [], &zid, REPORT), None);
    }
}
