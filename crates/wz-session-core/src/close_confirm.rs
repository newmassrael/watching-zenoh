// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session asks a peer ahead of a link's Close, to learn that the peer read all it was sent
//! (`close-confirm`): a query on a key no program is handed, whose Final the peer sends once it read
//! the query, and so all that went before it on the stream.
//!
//! The question is made of what the session holds, wherever it is written or its answer is read, so
//! no link keeps any of it: its id of the session's zid, its number of the count of the link's
//! frames, which stands once the link takes no more of them.

/// The question of a session to the peer of a link it closes
/// ([`SessionLinkActions::end_question`](crate::session_actions::SessionLinkActions::end_question)).
#[cfg(wz_close_asks)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseQuestion {
    /// The number of the frame it goes in.
    sn: crate::sn::Sn,
    /// The id its answer names.
    id: crate::wire_id::RequestId,
}

/// The question of a session of a build that asks none: there is no value of it.
#[cfg(not(wz_close_asks))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseQuestion {}

#[cfg(wz_close_asks)]
impl CloseQuestion {
    /// The most bytes a question takes: its frame's header and number, its request's header and id,
    /// its key under no id, and its query's header.
    pub const MAX_BYTES: usize = 1 + 10 + 1 + 5 + 2 + crate::wz_root::CLOSE_KEY.len() + 1;

    /// Whether `len` bytes are no more than a question takes.
    pub const fn takes(len: usize) -> bool {
        len <= Self::MAX_BYTES
    }

    /// The question of the session of `zid`, in the frame numbered `sn`. Its id is the session's own
    /// among the sessions of the peer, whose Finals zenoh-pico sends to each of them
    /// (`vendor/zenoh-pico/src/net/query.c` @ `z_result_t _z_session_send_reply_final(`), and has the
    /// high bit, which the ids of a session's gets reach last. `None` in a build that asks none.
    pub fn of(zid: &[u8], sn: crate::sn::Sn) -> Option<Self> {
        const PAST_GETS: crate::wire_id::RequestId = 1 << (crate::wire_id::RequestId::BITS - 1);
        let id = crate::wire_id::RequestNames::on_group(zid).turned(0) | PAST_GETS;
        Some(Self { sn, id })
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
                rid: self.id,
                key,
                query: &QueryParts::PLAIN,
            };
            // The query states no target, which is all a session's form tells one from another by.
            crate::lent_request::RequestWriter::new(parts, crate::policy::QueryForm::DEFAULT)
                .write_wire(out)
        });
        room.get(..written.ok()?)
    }

    /// Whether `batch`, what the peer sent, is the answer: a frame that begins with the question's
    /// Final, as a peer that answers what it reads sends it. One that gathers it behind other
    /// messages is not heard, and is waited for as one that does not answer.
    // Out of line: its reads of a frame's head and an id are the receive's own bodies.
    #[inline(never)]
    pub fn answered_by(&self, batch: &[u8]) -> bool {
        let rules = crate::ext_admit::ChainRules::BUILD;
        let Some(Ok((_, at))) = crate::inbound::parse_frame_in_place(rules, batch) else {
            return false;
        };
        let Some((header, rest)) = batch.get(at..).and_then(<[u8]>::split_first) else {
            return false;
        };
        header & 0x1F == wz_codecs::wire_const::N_MID_RESPONSE_FINAL
            && crate::vle::read_vle_u64(rest).is_some_and(|(id, _)| id == u64::from(self.id))
    }

    /// The answer a peer sends, a frame of its own that holds the Final alone
    /// ([`Self::answered_by`]), for the tests of the links that read one.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn answer(&self) -> [u8; 8] {
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, N_MID_RESPONSE_FINAL, T_MID_FRAME};
        // The id has its high bit (`Self::of`), so it takes five bytes.
        let part = |from: u32| (self.id.wrapping_shr(from) & 0x7f) as u8;
        [
            T_MID_FRAME | FLAG_T_FRAME_R,
            1,
            N_MID_RESPONSE_FINAL,
            part(0) | 0x80,
            part(7) | 0x80,
            part(14) | 0x80,
            part(21) | 0x80,
            part(28),
        ]
    }
}

#[cfg(not(wz_close_asks))]
impl CloseQuestion {
    /// The most bytes a question takes: none.
    pub const MAX_BYTES: usize = 0;

    /// No question takes `_len` bytes.
    pub const fn takes(_len: usize) -> bool {
        false
    }

    /// No question.
    pub fn of(_zid: &[u8], _sn: crate::sn::Sn) -> Option<Self> {
        None
    }

    /// The bytes of no question.
    pub fn write<'r>(&self, _room: &'r mut [u8; Self::MAX_BYTES]) -> Option<&'r [u8]> {
        match *self {}
    }

    /// Whether `_batch` answers no question.
    pub fn answered_by(&self, _batch: &[u8]) -> bool {
        match *self {}
    }

    /// The answer to no question.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn answer(&self) -> [u8; 8] {
        match *self {}
    }
}

#[cfg(all(test, wz_close_asks))]
mod tests {
    use super::CloseQuestion;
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
            let question = CloseQuestion::of(&ZID, sn).expect("the build asks");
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
    /// another message, a frame cut short. Turned red by an answer read by its kind alone
    /// ([`CloseQuestion::answered_by`]).
    #[test]
    fn a_question_is_answered_by_its_own_final_alone() {
        let question = CloseQuestion::of(&ZID, 5).expect("the build asks");
        let other = CloseQuestion::of(&[0xa2; 16], 5).expect("the build asks");
        assert_ne!(question.id, other.id, "CONTROL");
        assert_eq!(question.answer(), *frame(1, &final_of(question.id)));
        assert!(question.answered_by(&question.answer()));
        assert!(question.answered_by(&frame(9, &final_of(question.id))));
        assert!(!question.answered_by(&frame(9, &final_of(other.id))));
        assert!(!question.answered_by(&frame(9, &final_of(1))));
        assert!(!question.answered_by(&[T_MID_KEEP_ALIVE]));
        assert!(!question.answered_by(&frame(9, &[])));
        assert!(!question.answered_by(&[]));
        let whole = frame(9, &final_of(question.id));
        for len in 0..whole.len() {
            assert!(!question.answered_by(&whole[..len]), "cut at {len}");
        }
    }
}
