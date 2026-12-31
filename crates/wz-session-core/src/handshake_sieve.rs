// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A handshake message longer than the link's buffer, read through with the extensions the session
//! does not run passed over as their bytes arrive, so the message is read in the memory the link
//! already holds.
//!
//! A link's buffers hold the widest handshake message of the pinned release with every extension
//! it states on the message, and the authentication extension the session's own credentials make
//! (`crate::handshake_bound`). A peer may still send a longer one: an extension of a later
//! release, or an authentication extension of credentials this session does not hold. zenoh's
//! reader passes over every extension it does not know
//! (`commons/zenoh-codec/src/transport/init.rs` @ `has_ext = extension::skip(reader, "InitSyn", ext)?;`),
//! and an acceptor that holds no credentials leaves the peer's authentication unread
//! (`io/zenoh-transport/src/unicast/establishment/ext/auth/mod.rs` @ `(None, None) => {}`), so
//! such a message opens a link there. A link that refused it as longer than its buffer would
//! refuse what zenoh takes; a buffer as long as the longest message a peer may send is memory no
//! bound states.
//!
//! The sieve reads the message's fields up to its extension chain, then each extension's header
//! and the length in front of its body, and decides whether the extension stays:
//!
//! - a mandatory one stays, and the session refuses the message as zenoh does;
//! - one the release states on the message, the authentication extension apart, stays: the
//!   link's buffers hold all of them at their widest;
//! - the authentication extension stays when it fits the room the buffer holds beyond those
//!   (`AuthChains` of the session's credentials), and is passed over otherwise: the session then
//!   reads the message as one with no authentication, which a session that runs none reads alike
//!   and a session that runs one refuses on its own;
//! - the digest of the peer's key-id dictionary (`crate::extkeytable`), in a build that reads one,
//!   stays on an Init: the buffers are counted with it, and a peer whose digest was passed over
//!   would be read in a dictionary it said it does not hold;
//! - any other is passed over.
//!
//! An extension passed over is taken out of the bytes the buffer holds, its body as it arrives,
//! and when it ends the chain the header before it, the message's or the extension's, no longer
//! says that another follows. The bytes the session is handed are the message as the peer would
//! have written it without the extensions passed over.

use wz_codecs::vle::decode_zint;
use wz_codecs::wire_const;

use crate::ext_admit::{declared_identities, ExtCarrier};
use crate::ext_header::{
    ext_eid, EXT_ENC_MASK, EXT_ENC_UNIT, EXT_ENC_Z64, EXT_ENC_ZBUF, EXT_FLAG_M, EXT_FLAG_Z,
};
use crate::handshake_bound::HANDSHAKE_MESSAGE_MAX_BYTES;

/// The authentication extension of an Init and an Open, which carries what the session's
/// credentials make
/// (`commons/zenoh-protocol/src/transport/init.rs` @ `pub type Auth = zextzbuf!(0x3, false);`).
const AUTH: u8 = 0x03 | EXT_ENC_ZBUF;

/// The message id bits of a transport header
/// (`commons/zenoh-protocol/src/common/mod.rs` @ `pub const HEADER_MASK: u8 = !(0xff << HEADER_BITS);`).
pub(crate) const MID_MASK: u8 = 0x1f;

/// Why a sieve refused a unit: the link ends, as it ended on any unit longer than its buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SieveRefused {
    /// The unit is no Init and no Open, the only messages a peer sends before the batch is
    /// negotiated.
    NotHandshake,
    /// What stays of the unit does not fit the room.
    TooLong,
}

/// Where a sieve is in the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Its fields before the extension chain.
    Head,
    /// Its extension chain.
    Chain,
    /// Past the chain, or a chain it reads no further: what arrives stays.
    Rest,
}

/// The state of a unit being read through: a few numbers, kept by the link between its receives.
/// Every place is counted from the start of the unit's message, in the bytes that stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandshakeSieve {
    /// The bytes of the unit the stream has still to hand over.
    unread: u16,
    /// Where the next field the sieve reads starts.
    parsed: u16,
    /// The bytes of the body of an extension passed over the stream has still to hand over.
    skip: u16,
    /// Where the header lies whose chain flag says another extension follows the last one that
    /// stayed: the message's own, or that extension's.
    chain_at: u16,
    /// The most bytes that stay.
    room: u16,
    step: Step,
}

/// What the fields of a message before its chain come to.
pub(crate) enum Head {
    /// More bytes are needed to tell.
    Short,
    /// The unit is no handshake message.
    Not,
    /// The chain starts this many bytes in.
    Len(usize),
}

impl HandshakeSieve {
    /// A sieve for a unit of `len` bytes of which at most `room` stay.
    pub fn new(len: usize, room: usize) -> Self {
        let narrow = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        Self {
            unread: narrow(len),
            parsed: 0,
            skip: 0,
            chain_at: 0,
            room: narrow(room),
            step: Step::Head,
        }
    }

    /// The bytes of the unit the stream has still to hand over: a link reads no more than these,
    /// so the bytes behind the unit are never the sieve's.
    pub const fn unread(&self) -> usize {
        self.unread as usize
    }

    /// Whether the unit has been handed over whole: what stays is the message the session reads.
    pub const fn done(&self) -> bool {
        self.unread == 0
    }

    /// Count `len` more bytes of the unit still to be handed over: a framing that tells the
    /// unit's length as it reads it (a WebSocket message frame by frame, a serial frame behind its
    /// header) makes its sieve of no bytes and tells it each part before it hands the part's bytes
    /// over. Refused past the bytes a sieve counts.
    pub fn extend(&mut self, len: usize) -> Result<(), SieveRefused> {
        self.unread = u16::try_from(len)
            .ok()
            .and_then(|len| self.unread.checked_add(len))
            .ok_or(SieveRefused::TooLong)?;
        Ok(())
    }

    /// Read the bytes the stream added behind those that stayed: `unit[..kept]` stayed at the
    /// last call (zero at the first), `unit[kept..]` arrived since, all of the unit's. The bytes
    /// passed over are taken out of `unit` where they lie; the answer is how many stay at its
    /// front. While the unit is not whole, those leave one byte of the room free, so the stream
    /// can be read on for what is passed over.
    // Out of line, so a library's symbols name the sieve wherever it is linked
    // (`scripts/lib/capability_cost_gate.py`, `HANDSHAKE_SIEVE`).
    #[inline(never)]
    pub fn take(&mut self, unit: &mut [u8], kept: usize) -> Result<usize, SieveRefused> {
        let arrived = unit.len().saturating_sub(kept);
        self.unread = self
            .unread
            .saturating_sub(u16::try_from(arrived).unwrap_or(u16::MAX));
        let mut end = unit.len();
        loop {
            let at = usize::from(self.parsed);
            if self.skip > 0 {
                let passed = usize::from(self.skip).min(end.saturating_sub(at));
                pass_over(unit, at, passed, &mut end);
                self.skip = self
                    .skip
                    .saturating_sub(u16::try_from(passed).unwrap_or(u16::MAX));
                if self.skip > 0 {
                    break;
                }
            }
            match self.step {
                Step::Head => match head(unit.get(..end).unwrap_or_default()) {
                    Head::Short => break,
                    Head::Not => return Err(SieveRefused::NotHandshake),
                    Head::Len(len) => {
                        self.parsed = self.within(len)?;
                        let chained = unit.first().is_some_and(|&h| h & wire_const::FLAG_T_Z != 0);
                        self.step = if chained { Step::Chain } else { Step::Rest };
                    }
                },
                Step::Chain => {
                    let Some(&header) = unit.get(at).filter(|_| at < end) else {
                        break;
                    };
                    let after = unit.get(at.saturating_add(1)..end).unwrap_or_default();
                    let Some((lead, body)) = extension(header, after) else {
                        if header & EXT_ENC_MASK == EXT_ENC_MASK {
                            // A reserved encoding: no length to read past it. The session's
                            // reader refuses the message.
                            self.step = Step::Rest;
                            continue;
                        }
                        break;
                    };
                    let last = header & EXT_FLAG_Z == 0;
                    let message = unit.first().copied().unwrap_or_default();
                    if self.stays(message, header, lead.saturating_add(body)) {
                        self.parsed = self.within(at.saturating_add(lead).saturating_add(body))?;
                        self.chain_at = u16::try_from(at).unwrap_or(u16::MAX);
                    } else {
                        pass_over(unit, at, lead, &mut end);
                        self.skip = u16::try_from(body).unwrap_or(u16::MAX);
                        if last {
                            if let Some(before) = unit.get_mut(usize::from(self.chain_at)) {
                                *before &= !EXT_FLAG_Z;
                            }
                        }
                    }
                    if last {
                        self.step = Step::Rest;
                    }
                }
                Step::Rest => break,
            }
        }
        let room = usize::from(self.room);
        if end > room || (!self.done() && end == room) {
            return Err(SieveRefused::TooLong);
        }
        Ok(end)
    }

    /// `at` as a place in what stays, refused past the room.
    fn within(&self, at: usize) -> Result<u16, SieveRefused> {
        u16::try_from(at)
            .ok()
            .filter(|&at| at <= self.room)
            .ok_or(SieveRefused::TooLong)
    }

    /// Whether the extension of `header`, `len` bytes long, on the message of `message`'s
    /// header, stays.
    fn stays(&self, message: u8, header: u8, len: usize) -> bool {
        let eid = ext_eid(header);
        if header & EXT_FLAG_M != 0 {
            return true;
        }
        if eid == AUTH {
            return len <= usize::from(self.room).saturating_sub(HANDSHAKE_MESSAGE_MAX_BYTES);
        }
        #[cfg(feature = "shared-key-ids")]
        if message & MID_MASK == wire_const::T_MID_INIT
            && header & !EXT_FLAG_Z == crate::extkeytable::DICTIONARY_EXT_HEADER
        {
            return true;
        }
        declared_identities(ExtCarrier::Transport(message & MID_MASK))
            .is_some_and(|declared| declared.contains(&eid))
    }
}

/// Take `len` bytes at `at` out of `unit[..*end]`, what follows them moved up.
fn pass_over(unit: &mut [u8], at: usize, len: usize, end: &mut usize) {
    if let Some(held) = unit.get_mut(at..*end) {
        let len = len.min(held.len());
        held.copy_within(len.., 0);
        *end = end.saturating_sub(len);
    }
}

/// The bytes of an extension of `header` in front of its body, its header included, and the
/// bytes of its body, read off `after`, the bytes behind the header; `None` while the length is
/// not all there, and for the reserved encoding.
fn extension(header: u8, after: &[u8]) -> Option<(usize, usize)> {
    match header & EXT_ENC_MASK {
        EXT_ENC_UNIT => Some((1, 0)),
        EXT_ENC_Z64 => decode_zint(after).map(|(_, used)| (used.saturating_add(1), 0)),
        EXT_ENC_ZBUF => decode_zint(after).map(|(len, used)| {
            (
                used.saturating_add(1),
                usize::try_from(len).unwrap_or(usize::MAX),
            )
        }),
        _ => None,
    }
}

/// What the last extension of the identity of `header` carries in the chain whose first header lies at
/// `at` of `unit`: a z64's encoding, or a byte bundle without its length. None where the chain holds
/// none of the identity, and where it is cut short or holds an entry of the reserved encoding.
#[cfg(any(
    all(feature = "storage-profile", feature = "datagram-close-tag"),
    feature = "receiver-credit"
))]
pub(crate) fn last_said(unit: &[u8], mut at: usize, header: u8) -> Option<&[u8]> {
    let mut said = None;
    loop {
        let &entry = unit.get(at)?;
        let behind = at.checked_add(1)?;
        let (lead, len) = extension(entry, unit.get(behind..)?)?;
        let body = at.checked_add(lead)?;
        let end = body.checked_add(len)?;
        let from = if entry & EXT_ENC_MASK == EXT_ENC_ZBUF {
            body
        } else {
            behind
        };
        let carries = unit.get(from..end)?;
        if ext_eid(entry) == ext_eid(header) {
            said = Some(carries);
        }
        if entry & EXT_FLAG_Z == 0 {
            return said;
        }
        at = end;
    }
}

/// Where the extension chain of the message at the front of `held` starts: an Init's version,
/// zid and, with the S flag, its resolution and batch, and an InitAck's cookie behind them
/// (`commons/zenoh-codec/src/transport/init.rs` @ `let cookie: ZSlice = zodec.read(&mut *reader)?;`);
/// an Open's lease and initial sequence number, and an OpenSyn's cookie behind them
/// (`commons/zenoh-codec/src/transport/open.rs` @ `let initial_sn: TransportSn = self.codec.read(&mut *reader)?;`).
pub(crate) fn head(held: &[u8]) -> Head {
    let Some(&header) = held.first() else {
        return Head::Short;
    };
    let (fields, cookie) = match header & MID_MASK {
        wire_const::T_MID_INIT => {
            let Some(&flags) = held.get(2) else {
                return Head::Short;
            };
            let zid = usize::from(flags >> 4).saturating_add(1);
            let sized = if header & wire_const::FLAG_T_INIT_S != 0 {
                3
            } else {
                0
            };
            (
                zid.saturating_add(3).saturating_add(sized),
                header & wire_const::FLAG_T_INIT_A != 0,
            )
        }
        wire_const::T_MID_OPEN => {
            let Some(fields) = zint_end(held, 1).and_then(|at| zint_end(held, at)) else {
                return Head::Short;
            };
            (fields, header & wire_const::FLAG_T_OPEN_A == 0)
        }
        _ => return Head::Not,
    };
    if !cookie {
        return Head::Len(fields);
    }
    match held.get(fields..).and_then(decode_zint) {
        Some((len, used)) => Head::Len(
            fields
                .saturating_add(used)
                .saturating_add(usize::try_from(len).unwrap_or(usize::MAX)),
        ),
        None => Head::Short,
    }
}

/// Where the VLE at `at` of `held` ends; `None` while it is not all there.
fn zint_end(held: &[u8], at: usize) -> Option<usize> {
    held.get(at..)
        .and_then(decode_zint)
        .map(|(_, used)| at.saturating_add(used))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// The room of a link whose buffer holds the widest message of the release and `auth` bytes
    /// of the session's authentication besides.
    const fn room(auth: usize) -> usize {
        HANDSHAKE_MESSAGE_MAX_BYTES + auth
    }

    /// An extension of `id`, mandatory as `mandatory` says, with the ZBuf body `body`; `more`
    /// sets its chain flag.
    fn zbuf(id: u8, mandatory: bool, more: bool, body: &[u8]) -> Vec<u8> {
        let mut out = std::vec![
            id | EXT_ENC_ZBUF
                | if mandatory { EXT_FLAG_M } else { 0 }
                | if more { EXT_FLAG_Z } else { 0 }
        ];
        let mut len = [0; wz_codecs::vle::VLE_LEN];
        let used = wz_codecs::vle::encode_zint(&mut len, body.len() as u64);
        out.extend_from_slice(&len[..used]);
        out.extend_from_slice(body);
        out
    }

    /// The patch extension at level 1, a Z64 (`commons/zenoh-protocol/src/transport/init.rs` @
    /// `pub type Patch = zextz64!(0x7, false);`).
    fn patch(more: bool) -> Vec<u8> {
        std::vec![0x07 | EXT_ENC_Z64 | if more { EXT_FLAG_Z } else { 0 }, 1]
    }

    /// The fields of an InitSyn of a client whose zid is four bytes, with its resolution and
    /// batch, its chain flag as `chained` says.
    fn init_syn_head(chained: bool) -> Vec<u8> {
        let header = wire_const::T_MID_INIT
            | wire_const::FLAG_T_INIT_S
            | if chained { wire_const::FLAG_T_Z } else { 0 };
        std::vec![header, 0x09, 0x32, 1, 2, 3, 4, 0x2a, 0x40, 0x00]
    }

    /// `parts` joined.
    fn joined(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    /// Read `wire` through a sieve of `room`, handed over `piece` bytes at a time, as a link
    /// whose reads stop at the unit's end does: what stays, or the refusal.
    fn sifted(wire: &[u8], room: usize, piece: usize) -> Result<Vec<u8>, SieveRefused> {
        let mut sieve = HandshakeSieve::new(wire.len(), room);
        let mut held = Vec::new();
        let mut kept = 0;
        for part in wire.chunks(piece) {
            held.truncate(kept);
            held.extend_from_slice(part);
            kept = sieve.take(&mut held, kept)?;
        }
        assert!(sieve.done());
        held.truncate(kept);
        Ok(held)
    }

    /// An authentication extension longer than the room left for one is passed over, with its
    /// body, and the patch behind it stays: the message is the one the peer would have written
    /// without it, read whole or a byte at a time. The CONTROL is a room that holds it, which
    /// keeps the message as it came. Turned red by a sieve that keeps what it does not run, or
    /// loses what follows the extension it passes over.
    #[test]
    fn an_authentication_extension_past_the_room_is_passed_over_and_what_follows_stays() {
        let key = [0x5a; 523];
        let wire = joined(&[
            &init_syn_head(true),
            &zbuf(0x03, false, true, &key),
            &patch(false),
        ]);
        let without = joined(&[&init_syn_head(true), &patch(false)]);
        for piece in [1, 7, wire.len()] {
            assert_eq!(
                sifted(&wire, room(0), piece),
                Ok(without.clone()),
                "pieces of {piece}"
            );
        }
        assert_eq!(
            sifted(&wire, room(wire.len()), 1),
            Ok(wire.clone()),
            "CONTROL: a room that holds the extension keeps it"
        );
    }

    /// A unit whose length is told part by part, each part's bytes handed over behind it, is read
    /// as one told whole: the sieve is done only once every part told was handed over. A count
    /// past the bytes a sieve holds is refused. Turned red by an `extend` that does not add to
    /// what is still to come.
    #[test]
    fn a_length_told_in_parts_reads_as_one_told_whole() {
        let wire = joined(&[
            &init_syn_head(true),
            &zbuf(0x03, false, true, &[0x5a; 300]),
            &patch(false),
        ]);
        let without = joined(&[&init_syn_head(true), &patch(false)]);
        let mut sieve = HandshakeSieve::new(0, room(0));
        let mut held = Vec::new();
        let mut kept = 0;
        for part in wire.chunks(41) {
            sieve.extend(part.len()).expect("a part a sieve counts");
            held.truncate(kept);
            held.extend_from_slice(part);
            kept = sieve.take(&mut held, kept).expect("what stays fits");
        }
        assert!(sieve.done());
        held.truncate(kept);
        assert_eq!(held, without);
        let mut full = HandshakeSieve::new(usize::from(u16::MAX), room(0));
        assert_eq!(full.extend(1), Err(SieveRefused::TooLong));
    }

    /// An extension the release does not state on the message is passed over whatever the room;
    /// one it states stays. When the one passed over ends the chain, the extension before it no
    /// longer says another follows, and when it was the only one, the message's header no longer
    /// says it has any. Turned red by a chain flag left set on what is now the last header.
    #[test]
    fn an_unknown_extension_is_passed_over_and_the_chain_ends_where_it_did() {
        let unknown = [0x11; 40];
        let last = joined(&[
            &init_syn_head(true),
            &patch(true),
            &zbuf(0x0d, false, false, &unknown),
        ]);
        assert_eq!(
            sifted(&last, room(0), 3),
            Ok(joined(&[&init_syn_head(true), &patch(false)]))
        );
        let only = joined(&[&init_syn_head(true), &zbuf(0x0d, false, false, &unknown)]);
        assert_eq!(sifted(&only, room(0), 3), Ok(init_syn_head(false)));
    }

    /// The digest of the peer's dictionary stays on an Init past an extension passed over, and is
    /// passed over on an Open, which states none. Turned red by a sieve that keeps what the
    /// release states alone.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_dictionarys_digest_stays_on_an_init() {
        let digest = [crate::extkeytable::DICTIONARY_EXT_HEADER, 0x2a];
        let unknown = zbuf(0x0d, false, true, &[0x44; 40]);
        let wire = joined(&[&init_syn_head(true), &unknown, &digest]);
        assert_eq!(
            sifted(&wire, room(0), 3),
            Ok(joined(&[&init_syn_head(true), &digest]))
        );
        let open_ack = |flags: u8| [wire_const::T_MID_OPEN | flags, 0x90, 0x4e, 7];
        let chained = open_ack(wire_const::FLAG_T_OPEN_A | wire_const::FLAG_T_Z);
        assert_eq!(
            sifted(&joined(&[&chained, &digest]), room(0), 3),
            Ok(open_ack(wire_const::FLAG_T_OPEN_A).to_vec())
        );
    }

    /// A mandatory extension stays, known or not: the session's reader refuses a message whose
    /// mandatory extension it does not know, as zenoh's does. Kept past the room, the unit is
    /// refused. Turned red by a sieve that passes over a mandatory extension, which hands the
    /// session a message it would take.
    #[test]
    fn a_mandatory_extension_stays_and_past_the_room_refuses_the_unit() {
        let wire = joined(&[&init_syn_head(true), &zbuf(0x0d, true, false, &[0x22; 8])]);
        assert_eq!(sifted(&wire, room(0), 2), Ok(wire.clone()));
        let long = joined(&[&init_syn_head(true), &zbuf(0x0d, true, false, &[0x22; 600])]);
        assert_eq!(sifted(&long, room(0), 64), Err(SieveRefused::TooLong));
    }

    /// The fields an InitAck's cookie and an OpenSyn's lease, sequence number and cookie make are
    /// read past, and the chain behind them is read as an InitSyn's is. An OpenAck has no cookie.
    /// Turned red by a head that reads a cookie where the message has none or none where it has.
    #[test]
    fn the_chain_is_found_behind_each_handshake_messages_fields() {
        let unknown = zbuf(0x0d, false, false, &[0x33; 30]);
        let mut init_ack = init_syn_head(true);
        init_ack[0] |= wire_const::FLAG_T_INIT_A;
        init_ack.extend_from_slice(&[3, 0xc0, 0xc1, 0xc2]);
        let open_syn = std::vec![
            wire_const::T_MID_OPEN | wire_const::FLAG_T_Z,
            0x90,
            0x4e,
            7,
            2,
            0xc0,
            0xc1
        ];
        let open_ack = std::vec![
            wire_const::T_MID_OPEN | wire_const::FLAG_T_OPEN_A | wire_const::FLAG_T_Z,
            0x90,
            0x4e,
            7
        ];
        for head in [init_ack, open_syn, open_ack] {
            let wire = joined(&[&head, &unknown]);
            let mut ends = head.clone();
            ends[0] &= !wire_const::FLAG_T_Z;
            assert_eq!(sifted(&wire, room(0), 5), Ok(ends), "{head:02x?}");
        }
    }

    /// A unit that is no handshake message is refused, as the link refused any unit longer than
    /// its buffer; so is one whose fields alone pass the room. Turned red by a sieve that reads a
    /// batch of the data plane as a handshake.
    #[test]
    fn a_unit_that_is_no_handshake_or_whose_fields_pass_the_room_is_refused() {
        let frame = std::vec![wire_const::T_MID_FRAME, 0, 0, 0];
        assert_eq!(sifted(&frame, room(0), 4), Err(SieveRefused::NotHandshake));
        let mut cookie = init_syn_head(false);
        cookie[0] |= wire_const::FLAG_T_INIT_A;
        cookie.extend_from_slice(&[0x80, 0x08]);
        cookie.resize(cookie.len() + 1024, 0);
        assert_eq!(sifted(&cookie, room(0), 64), Err(SieveRefused::TooLong));
    }
}
