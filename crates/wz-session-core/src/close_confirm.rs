// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session asks a peer ahead of a link's Close, to learn that the peer read all it was sent
//! (`close-confirm`): a query on a key no program is handed, whose Final the peer sends once it read
//! the query, and so all that went before it on the stream.
//!
//! A session settles whether it asks once, as it tells a link its end, and the link remembers that it was
//! asked through: its turns alone say when the question or its answer is needed
//! (`CloseTurn::Asks` in `wz-runtime-coop`), so a close that asks nothing pays for none of it.
//!
//! The question is made of what the session holds, so no link keeps any of it. It has two halves, each
//! of whoever may read what it is made of: its number is the next of the link's frames, read under the
//! link's send place by who writes it, and the id its answer names is made of the session's zid alone,
//! so the link's reader, which holds no place, hears the answer by that.

/// The question of a session to the peer of a link it closes
/// ([`SessionLinkActions::end_question`](crate::session_actions::SessionLinkActions::end_question)).
#[cfg(wz_close_asks)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseQuestion {
    /// The number of the frame it goes in.
    sn: crate::sn::Sn,
    /// What it is answered by.
    answer: CloseAnswer,
}

/// The answer a session waits for once it asked
/// ([`SessionLinkActions::answer_awaited`](crate::session_actions::SessionLinkActions::answer_awaited)).
#[cfg(wz_close_asks)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseAnswer {
    /// The id it names.
    id: crate::wire_id::RequestId,
}

/// The question of a session of a build that asks none: there is no value of it.
#[cfg(not(wz_close_asks))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseQuestion {}

/// The answer to no question: there is no value of it.
#[cfg(not(wz_close_asks))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAnswer {}

/// Whose turn of a link's close it is, where its session asks the peer.
#[derive(Clone, Copy, Debug)]
pub enum CloseAsks<'q> {
    /// Its writer's, who holds the link's send place: it writes the question where the link kept it
    /// for want of room.
    Writes(&'q CloseQuestion),
    /// Its reader's, who holds none: it hears the answer, and leaves a question the link still keeps,
    /// and the Close behind it, to the writer.
    Hears(&'q CloseAnswer),
}

#[cfg(wz_close_asks)]
impl CloseQuestion {
    /// The most bytes a question takes: its frame's header and number, its request's header and id,
    /// its key under no id, and its query's header.
    pub const MAX_BYTES: usize = 1 + 10 + 1 + 5 + 2 + crate::wz_root::CLOSE_KEY.len() + 1;

    /// Whether a session of the build may ask: one whose domain of `close-confirm` holds `query`.
    pub const MAY_ASK: bool = {
        use crate::policy::CloseConfirm;
        <CloseConfirm as crate::policy_binding::PolicyValue>::DOMAIN
            .contains_index(CloseConfirm::Query as usize)
    };

    /// Whether `len` bytes are no more than a question takes, in a build that asks.
    pub const fn takes(len: usize) -> bool {
        Self::MAY_ASK && len <= Self::MAX_BYTES
    }

    /// The question answered by `answer`, in the frame numbered `sn`.
    pub const fn of(answer: CloseAnswer, sn: crate::sn::Sn) -> Self {
        Self { sn, answer }
    }

    /// The question's bytes, a batch of its own, written at the front of `room`.
    // Out of line: the session's end and a link that kept the question for want of room write it.
    #[inline(never)]
    pub fn write<'r>(&self, room: &'r mut [u8; Self::MAX_BYTES]) -> Option<&'r [u8]> {
        use crate::query_parts::{GetParts, QueryParts};
        let key = crate::wire_key::WireKey::literal(crate::wz_root::CLOSE_KEY)?;
        let written = crate::tx_buf::over_slice(room, |out| {
            let flags = crate::frame_encode::frame_flags(true);
            crate::frame_encode::begin_frame(out, crate::sn::to_wire(self.sn), flags, None);
            let parts = GetParts {
                rid: self.answer.id,
                key,
                query: &QueryParts::PLAIN,
            };
            // The query states no target, which is all a session's form tells one from another by.
            crate::lent_request::RequestWriter::new(parts, crate::policy::QueryForm::DEFAULT)
                .write_wire(out)
        });
        room.get(..written.ok()?)
    }
}

#[cfg(wz_close_asks)]
impl CloseAnswer {
    /// What the session of `zid` is answered by. Its id is the session's own among the sessions of
    /// the peer, whose Finals zenoh-pico sends to each of them
    /// (`vendor/zenoh-pico/src/net/query.c` @ `z_result_t _z_session_send_reply_final(`), and has the
    /// high bit, which the ids of a session's gets reach last. `None` in a build that asks none.
    pub fn of(zid: &[u8]) -> Option<Self> {
        const PAST_GETS: crate::wire_id::RequestId = 1 << (crate::wire_id::RequestId::BITS - 1);
        let id = crate::wire_id::RequestNames::on_group(zid).turned(0) | PAST_GETS;
        Some(Self { id })
    }

    /// Byte `place` of the id as the answer names it: seven bits of it from the lowest on, with the high
    /// bit in each but the last. An id has its high bit (`Self::of`), so it takes `ID_BYTES`.
    fn id_byte(&self, place: u8) -> u8 {
        let bits = (self.id.wrapping_shr(u32::from(place).wrapping_mul(7)) & 0x7f) as u8;
        match place.wrapping_add(1) < ID_BYTES {
            true => bits | 0x80,
            false => bits,
        }
    }

    /// The answer a peer sends, a frame of its own that holds the Final alone
    /// ([`AnswerScan::reads`]), for the tests of the links that read one.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn bytes(&self) -> [u8; 8] {
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, N_MID_RESPONSE_FINAL, T_MID_FRAME};
        let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|place| self.id_byte(place));
        let head = T_MID_FRAME | FLAG_T_FRAME_R;
        [head, 1, N_MID_RESPONSE_FINAL, a, b, c, d, e]
    }
}

/// How many bytes the id of an answer takes on the wire (`CloseAnswer::of`).
#[cfg(wz_close_asks)]
const ID_BYTES: u8 = 5;

/// Where a close stands in what its peer sends on a stream, batches each behind their length of two
/// bytes, as it looks for the answer: a finite automaton over the bytes, whose state is one word. So the
/// close needs no room for a batch, however long one is and wherever its reads cut it.
///
/// A batch is the answer where it is a frame that begins with the question's Final, as a peer that
/// answers what it reads sends it. One that gathers it behind other messages is not heard, and is
/// waited for as one that does not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnswerScan {
    /// The bytes of the batch yet to come, or the first byte of its length (`Self::HIGH`).
    left: u16,
    /// What the next byte is.
    at: u8,
}

impl AnswerScan {
    /// Between two batches: the next byte is the low one of a length.
    pub const START: Self = Self {
        left: 0,
        at: Self::LOW,
    };
    const LOW: u8 = 0;

    /// Where a scan stands that said so as this word ([`Self::word`]).
    pub const fn at(word: usize) -> Self {
        Self {
            left: (word >> 8) as u16,
            at: word as u8,
        }
    }

    /// Where the scan stands, in a word.
    pub const fn word(self) -> usize {
        (self.left as usize) << 8 | self.at as usize
    }
}

#[cfg(wz_close_asks)]
impl AnswerScan {
    /// The high byte of the length.
    const HIGH: u8 = 1;
    /// The batch's first byte.
    const HEAD: u8 = 2;
    /// A byte of the frame's number, of a frame with no extension and of one with some.
    const NUMBER: u8 = 3;
    const NUMBER_CHAINED: u8 = 4;
    /// The header of an extension.
    const CHAIN: u8 = 5;
    /// A byte of an extension's number, the last extension's and another's.
    const VALUE: u8 = 6;
    const VALUE_CHAINED: u8 = 7;
    /// The header of the frame's first message.
    const FINAL: u8 = 8;
    /// Nothing the answer is made of: the batch is passed over.
    const PAST: u8 = 9;
    /// The first byte of the Final's id, and the others in turn after it.
    const ID: u8 = 10;

    /// Read `bytes`, what the peer sent behind what the scan read before: whether the answer ends in
    /// them, behind which nothing is read.
    // Out of line: a link's turn reads what its session had left of the stream, and what it reads.
    #[inline(never)]
    pub fn reads(&mut self, answer: &CloseAnswer, mut bytes: &[u8]) -> bool {
        while let Some((&byte, rest)) = bytes.split_first() {
            bytes = rest;
            match self.at {
                Self::LOW => {
                    *self = Self {
                        left: u16::from(byte),
                        at: Self::HIGH,
                    };
                    continue;
                }
                Self::HIGH => {
                    self.left |= u16::from(byte) << 8;
                    self.at = Self::HEAD;
                }
                at => {
                    self.left = self.left.wrapping_sub(1);
                    self.at = Self::after(at, byte, answer);
                    if self.at == Self::ID.wrapping_add(ID_BYTES) {
                        *self = Self::START;
                        return true;
                    }
                }
            }
            if self.at == Self::PAST {
                let over = bytes.len().min(usize::from(self.left));
                bytes = bytes.get(over..).unwrap_or_default();
                // No more than `left`, which is a `u16`.
                self.left = self.left.wrapping_sub(over as u16);
            }
            if self.left == 0 {
                *self = Self::START;
            }
        }
        false
    }

    /// What follows `byte` of a batch, which was read as `at` says.
    fn after(at: u8, byte: u8, answer: &CloseAnswer) -> u8 {
        use crate::ext_header::{EXT_ENC_MASK, EXT_ENC_UNIT, EXT_ENC_Z64, EXT_FLAG_Z};
        use wz_codecs::wire_const::{FLAG_T_Z, N_MID_RESPONSE_FINAL, T_MID_FRAME};
        const MID: u8 = 0x1f;
        let more = byte & 0x80 != 0;
        match at {
            Self::HEAD if byte & MID == T_MID_FRAME => match byte & FLAG_T_Z {
                0 => Self::NUMBER,
                _ => Self::NUMBER_CHAINED,
            },
            Self::NUMBER | Self::NUMBER_CHAINED | Self::VALUE | Self::VALUE_CHAINED if more => at,
            Self::NUMBER | Self::VALUE => Self::FINAL,
            Self::NUMBER_CHAINED | Self::VALUE_CHAINED => Self::CHAIN,
            // A frame's extensions carry no bytes of a length of their own.
            Self::CHAIN => match (byte & EXT_ENC_MASK, byte & EXT_FLAG_Z) {
                (EXT_ENC_UNIT, 0) => Self::FINAL,
                (EXT_ENC_UNIT, _) => Self::CHAIN,
                (EXT_ENC_Z64, 0) => Self::VALUE,
                (EXT_ENC_Z64, _) => Self::VALUE_CHAINED,
                _ => Self::PAST,
            },
            Self::FINAL if byte & MID == N_MID_RESPONSE_FINAL => Self::ID,
            at if at >= Self::ID && byte == answer.id_byte(at.wrapping_sub(Self::ID)) => {
                at.wrapping_add(1)
            }
            _ => Self::PAST,
        }
    }
}

#[cfg(not(wz_close_asks))]
impl AnswerScan {
    /// Whether the answer to no question ends in `_bytes`.
    pub fn reads(&mut self, answer: &CloseAnswer, _bytes: &[u8]) -> bool {
        match *answer {}
    }
}

#[cfg(not(wz_close_asks))]
impl CloseQuestion {
    /// The most bytes a question takes: none.
    pub const MAX_BYTES: usize = 0;

    /// No session of the build asks.
    pub const MAY_ASK: bool = false;

    /// No question takes `_len` bytes.
    pub const fn takes(_len: usize) -> bool {
        false
    }

    /// The question of no answer.
    pub const fn of(answer: CloseAnswer, _sn: crate::sn::Sn) -> Self {
        match answer {}
    }

    /// The bytes of no question.
    pub fn write<'r>(&self, _room: &'r mut [u8; Self::MAX_BYTES]) -> Option<&'r [u8]> {
        match *self {}
    }
}

#[cfg(not(wz_close_asks))]
impl CloseAnswer {
    /// No answer.
    pub fn of(_zid: &[u8]) -> Option<Self> {
        None
    }

    /// The bytes of no answer.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn bytes(&self) -> [u8; 8] {
        match *self {}
    }
}

#[cfg(all(test, wz_close_asks))]
mod tests {
    use super::{AnswerScan, CloseAnswer, CloseQuestion};
    use alloc::vec;
    use alloc::vec::Vec;
    use wz_codecs::wire_const::{N_MID_RESPONSE_FINAL, T_MID_FRAME, T_MID_KEEP_ALIVE};

    const ZID: [u8; 16] = [0xa1; 16];

    /// A reliable frame of `number` that carries `records`.
    fn frame(number: u8, records: &[u8]) -> Vec<u8> {
        let mut out = vec![T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R, number];
        out.extend(records);
        out
    }

    /// The Final of the request `id`.
    fn final_of(id: u32) -> Vec<u8> {
        let mut out = vec![N_MID_RESPONSE_FINAL];
        let mut rest = id;
        while rest > 0x7f {
            out.push(rest as u8 | 0x80);
            rest >>= 7;
        }
        out.push(rest as u8);
        out
    }

    /// The bytes of a question are a frame of its number that holds one request, whose key is
    /// [`CLOSE_KEY`](crate::wz_root::CLOSE_KEY) under no id, and no value a session's numbers reach
    /// takes more than its room. Turned red by a room short of a field
    /// ([`CloseQuestion::MAX_BYTES`]).
    #[test]
    fn a_question_is_one_query_on_the_close_key_and_fits_its_room() {
        for sn in [0, 5, crate::sn::Sn::MAX] {
            let answer = CloseAnswer::of(&ZID).expect("the build asks");
            let question = CloseQuestion::of(answer, sn);
            let mut room = [0; CloseQuestion::MAX_BYTES];
            let bytes = question.write(&mut room).expect("the room holds it");
            let key = crate::wz_root::CLOSE_KEY.as_bytes();
            let at = bytes.windows(key.len()).position(|window| window == key);
            let at = at.expect("the key as text");
            assert_eq!(bytes[0] & 0x1f, T_MID_FRAME, "{bytes:02x?}");
            assert_eq!(
                bytes[at - 2..at],
                [0, u8::try_from(key.len()).expect("a short key")],
                "the key is under no id: {bytes:02x?}"
            );
            assert_eq!(bytes.len(), at + key.len() + 1, "the query's header alone");
        }
    }

    /// The answer is the Final of the question's own id at the front of a frame, and nothing else a
    /// peer sends is: another id's Final, one of a session of another zid, a KeepAlive, a frame of
    /// another message, a frame cut short, one whose first message is another. An answer behind the
    /// frame's extensions is heard. Each batch is read the same however its reads cut it, behind one of
    /// another kind and ahead of the answer, which is heard past it whatever it was. Turned red by an
    /// answer read by its kind alone (`AnswerScan::after`), or a scan that loses its place in a batch.
    #[test]
    fn a_question_is_answered_by_its_own_final_alone() {
        let answer = CloseAnswer::of(&ZID).expect("the build asks");
        let other = CloseAnswer::of(&[0xa2; 16]).expect("the build asks");
        assert_ne!(answer.id, other.id, "CONTROL");
        assert_eq!(answer.bytes(), *frame(1, &final_of(answer.id)));
        let batch = |unit: &[u8]| {
            let len = u16::try_from(unit.len()).expect("a short batch");
            [&len.to_le_bytes()[..], unit].concat()
        };
        // Whether the answer is heard in `stream`, read `by` bytes at a time.
        let heard = |stream: &[u8], by: usize| {
            let mut word = AnswerScan::START.word();
            stream.chunks(by).any(|read| {
                let mut scan = AnswerScan::at(word);
                let heard = scan.reads(&answer, read);
                word = scan.word();
                heard
            })
        };
        let is_answer = |unit: &[u8]| {
            let stream = batch(unit);
            let behind = [&batch(&[T_MID_KEEP_ALIVE])[..], &stream].concat();
            let ahead = [&stream[..], &batch(&answer.bytes())].concat();
            let answered = heard(&stream, stream.len());
            for by in 1..=ahead.len() {
                assert_eq!(heard(&stream, by), answered, "by {by}: {unit:02x?}");
                assert_eq!(heard(&behind, by), answered, "by {by}: {unit:02x?}");
                assert!(heard(&ahead, by), "by {by}, past {unit:02x?}");
            }
            answered
        };
        let last = final_of(answer.id);
        assert!(is_answer(&answer.bytes()));
        assert!(is_answer(&frame(9, &last)));
        assert!(is_answer(&frame(9, &[&last[..], &last].concat())));
        assert!(!is_answer(&frame(9, &final_of(other.id))));
        assert!(!is_answer(&frame(9, &final_of(1))));
        assert!(!is_answer(&frame(9, &[&final_of(1)[..], &last].concat())));
        assert!(!is_answer(&[T_MID_KEEP_ALIVE]));
        assert!(!is_answer(&frame(9, &[])));
        assert!(!is_answer(&[]));
        assert!(!is_answer(&vec![T_MID_FRAME; 600]));
        let whole = frame(9, &last);
        for len in 0..whole.len() {
            assert!(!is_answer(&whole[..len]), "cut at {len}");
        }

        // A number of two bytes, behind which lie an extension of a number and one of no body.
        use crate::ext_header::{EXT_ENC_Z64, EXT_ENC_ZBUF, EXT_FLAG_Z};
        let head = T_MID_FRAME | wz_codecs::wire_const::FLAG_T_Z;
        let chained = [
            head,
            0x81,
            0x01,
            EXT_FLAG_Z | EXT_ENC_Z64 | 1,
            0x85,
            0x01,
            2,
        ];
        assert!(is_answer(&[&chained[..], &last].concat()));
        // One of bytes, which no frame has.
        let carries = [head, 1, EXT_ENC_ZBUF | 1, 0];
        assert!(!is_answer(&[&carries[..], &last].concat()));
    }
}
