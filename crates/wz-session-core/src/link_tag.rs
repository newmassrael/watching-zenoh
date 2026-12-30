// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tag of a datagram link: how the two ends of one know the messages of their handshake and its
//! Close from late ones of another session of the same two addresses (the policy
//! `datagram-close-tag`, off by default).
//!
//! A Close is two bytes, its header and its reason, and says nothing of whose it is. Over a stream it
//! can only be the stream's. Over a datagram link it is read by whoever holds the address, so one the
//! network kept back, or carries twice, ends the next session between the same two addresses; both
//! upstreams read it so. Those are the same addresses only where the node that dials binds its port
//! (`#bind=`), since each dial takes another port otherwise.
//!
//! The rule is the Verification Tag of SCTP (RFC 9260, 3.3.2, 8.5 and 8.5.1), with one tag for both
//! ways. The node that dials draws 32 bits anew for each try and says them on its InitSyn. A listener
//! that knows the tag, and opens a link by the cookie of that link alone, says it back on its InitAck,
//! and from there on both say it on what they send of the handshake and on the Close. An end that heard its peer say the tag takes no message of the
//! handshake and no Close but one that carries it; one that has not takes an untagged one as a peer
//! that knows no tag sends it. `docs/formal/link-tag` holds the model of it, what each part keeps, and
//! the two things the rule does not keep.
//!
//! # A peer that does not know the extension
//!
//! The entry is not mandatory, and the one message such a peer is ever sent it in is the InitSyn of a
//! node that turned the policy on: it answers with none, and nothing after carries one. None ends the
//! link or the session for it:
//!
//! - zenoh 1.10.2 reads past an entry it does not know unless it is mandatory
//!   (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`);
//! - zenoh-pico 1.10.2 does the same (`vendor/zenoh-pico/src/protocol/codec/transport.c` @
//!   `} else if (_Z_MSG_EXT_IS_MANDATORY(extension->_header)) {`), and echoes nothing;
//! - a wz node without the tag, or whose policy is off, reads past it (`crate::ext_admit`), and so
//!   does one whose list of key ids is fixed when it is built, whose digest is another entry.
//!
//! With each of them both ends read a Close as with the policy off. Were a peer to end the attempt for
//! the entry all the same, the open would fail and no session would be cut short.

use core::num::NonZeroU32;
use core::sync::atomic::Ordering;

use wz_codecs::vle::decode_zint;
use wz_codecs::wire_const;

use crate::entropy::EntropySource;
use crate::ext_header::{establishment_ext_id, ext_eid, EXT_ENC_Z64, EXT_FLAG_Z};
use crate::handshake_sieve::{extension, head, Head, MID_MASK};
use crate::lent_layout::{Entry, EntryBody};
use crate::runtime_cell::WordCell;

/// The entry's header: its id, the z64 encoding, and no mandatory bit.
pub const LINK_TAG_EXT_HEADER: u8 = establishment_ext_id::LINK_TAG | EXT_ENC_Z64;

/// The most bytes the entry takes: its header and a `u32` at its widest.
pub const LINK_TAG_MAX_BYTES: usize = 1 + wz_codecs::vle::zint_len(u32::MAX as u64);

/// The entry that says `tag`.
pub(crate) fn entry(tag: NonZeroU32) -> Entry<'static> {
    Entry {
        header: LINK_TAG_EXT_HEADER,
        body: EntryBody::Zint(u64::from(tag.get())),
    }
}

/// A tag for one try, drawn from `entropy`: none where it gives none, and the try then says none.
pub fn drawn<E: EntropySource + ?Sized>(entropy: &mut E) -> Option<NonZeroU32> {
    let draw = entropy.try_next_u64().ok()?;
    NonZeroU32::new(draw as u32).or_else(|| NonZeroU32::new((draw >> 32) as u32))
}

/// The tag the transport message at the front of `unit` says: an Init's, an Open's or a Close's. The
/// last entry of the identity, as a chain's other entries are read. None for another message, for one
/// whose chain is cut short, and for a value no tag has.
pub fn said(unit: &[u8]) -> Option<NonZeroU32> {
    let &message = unit.first()?;
    if message & wire_const::FLAG_T_Z == 0 {
        return None;
    }
    let mut at = if message & MID_MASK == wire_const::T_MID_CLOSE {
        crate::close_reason::CLOSE_BYTES
    } else {
        match head(unit) {
            Head::Len(at) => at,
            Head::Short | Head::Not => return None,
        }
    };
    let mut tag = None;
    loop {
        let &header = unit.get(at)?;
        let after = unit.get(at.checked_add(1)?..)?;
        let (lead, body) = extension(header, after)?;
        if ext_eid(header) == ext_eid(LINK_TAG_EXT_HEADER) {
            tag = decode_zint(after)
                .and_then(|(value, _)| u32::try_from(value).ok())
                .and_then(NonZeroU32::new);
        }
        at = at.checked_add(lead)?.checked_add(body)?;
        if header & EXT_FLAG_Z == 0 {
            return tag.filter(|_| at <= unit.len());
        }
    }
}

/// What one end of a link holds of its tag, in one word: the tag, whether this end's messages say it,
/// and whether the peer was heard to. Written by the turn that steps the link, and read by whoever
/// sends its Close.
#[derive(Debug)]
pub struct LinkTag<W: WordCell>(W);

impl<W: WordCell> LinkTag<W> {
    /// This end's Open and Close say the tag.
    const SAYS: u64 = 1 << 32;
    /// The peer said it, so nothing without it is the peer's.
    const KNOWN: u64 = 1 << 33;

    /// None held.
    pub fn new() -> Self {
        Self(W::new(0))
    }

    fn held(word: u64) -> Option<NonZeroU32> {
        NonZeroU32::new(word as u32)
    }

    fn put(&self, word: u64) {
        self.0.store(word, Ordering::Relaxed);
    }

    fn word(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    /// The node that dials begins a try with `tag`, which its Init alone says until its peer answers it.
    pub fn begins(&self, tag: Option<NonZeroU32>) {
        self.put(tag.map_or(0, |tag| u64::from(tag.get())));
    }

    /// The listener takes the InitSyn that said `tag`, and says it from its InitAck on: none for one
    /// that would open the link by any cookie, which cannot learn who opened it.
    pub fn answers(&self, tag: Option<NonZeroU32>) {
        self.put(tag.map_or(0, |tag| u64::from(tag.get()) | Self::SAYS));
    }

    /// The peer answered with the tag held.
    pub fn heard(&self) {
        self.put(self.word() | Self::SAYS | Self::KNOWN);
    }

    /// The link opens: one whose peer was never heard to say the tag says none from here on, its peer
    /// reading none.
    pub fn opens(&self) {
        if self.word() & Self::KNOWN == 0 {
            self.clear();
        }
    }

    /// Nothing is held: the next try's link is another.
    pub fn clear(&self) {
        self.put(0);
    }

    /// What this end's Init says.
    pub fn offered(&self) -> Option<NonZeroU32> {
        Self::held(self.word())
    }

    /// What this end's Open and Close say.
    pub fn says(&self) -> Option<NonZeroU32> {
        let word = self.word();
        Self::held(word).filter(|_| word & Self::SAYS != 0)
    }

    /// Whether a message of the handshake, or a Close, that says `said` is this link's: the one that says
    /// its tag, and one that says none while the peer was not heard to say it.
    pub fn takes(&self, said: Option<NonZeroU32>) -> bool {
        let word = self.word();
        match said {
            Some(_) => Self::held(word) == said,
            None => word & Self::KNOWN == 0,
        }
    }
}

impl<W: WordCell> Default for LinkTag<W> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entropy::EntropyUnavailable;
    use core::cell::Cell;

    const TAG: Option<NonZeroU32> = NonZeroU32::new(0x1234_5678);
    const OTHER: Option<NonZeroU32> = NonZeroU32::new(7);
    /// The entry that says [`TAG`], the last of its chain.
    const ENTRY: [u8; 6] = [0x2c, 0xf8, 0xac, 0xd1, 0x91, 0x01];

    /// The entry's bytes behind each message that says a tag: an Init of either kind, an Open of either
    /// kind and a Close, alone and behind another entry. Turned red by a chain read from another place.
    #[test]
    fn each_message_that_carries_the_entry_says_its_tag() {
        let init_syn = [0x81, 0x09, 0x32, 1, 2, 3, 4];
        let init_ack = [
            0xe1, 0x09, 0x30, 1, 2, 3, 4, 0x0a, 0x00, 0x08, 0x02, 0xaa, 0xbb,
        ];
        let open_syn = [0x82, 0x90, 0x4e, 0x00, 0x02, 0xaa, 0xbb];
        let open_ack = [0xa2, 0x90, 0x4e, 0x00];
        let close = [0xa3, 0x05];
        for message in [
            &init_syn[..],
            &init_ack[..],
            &open_syn[..],
            &open_ack[..],
            &close[..],
        ] {
            assert_eq!(said(&[message, &ENTRY[..]].concat()), TAG, "{message:02x?}");
            let patch = [0xa7, 0x01];
            let behind = [message, &patch[..], &ENTRY[..]].concat();
            assert_eq!(said(&behind), TAG, "behind the patch level: {message:02x?}");
            let mut before = ENTRY;
            before[0] |= EXT_FLAG_Z;
            let ahead = [message, &before[..], &[0x27, 0x01][..]].concat();
            assert_eq!(
                said(&ahead),
                TAG,
                "ahead of the patch level: {message:02x?}"
            );
        }
    }

    /// No chain, a chain without the entry, one of another encoding on its id, a value no tag has, a
    /// chain cut short and another message say none.
    #[test]
    fn what_says_no_tag() {
        assert_eq!(said(&[]), None);
        assert_eq!(said(&[0x23, 0x05]), None, "a Close as upstream writes it");
        assert_eq!(
            said(&[&[0x23, 0x05][..], &ENTRY[..]].concat()),
            None,
            "no chain is announced"
        );
        assert_eq!(said(&[0x83, 0x05, 0x27, 0x01]), None, "another entry alone");
        assert_eq!(
            said(&[0x83, 0x05, 0x4c, 0x01, 0x01]),
            None,
            "bytes on its id"
        );
        assert_eq!(said(&[0x83, 0x05, 0x2c, 0x00]), None, "zero");
        assert_eq!(
            said(&[0x83, 0x05, 0x2c, 0x80, 0x80, 0x80, 0x80, 0x10]),
            None,
            "past 32 bits"
        );
        for len in 2..8 {
            let whole = [&[0x83, 0x05][..], &ENTRY[..]].concat();
            assert_eq!(said(&whole[..len]), None, "cut to {len}");
        }
        assert_eq!(
            said(&[&[0x84][..], &ENTRY[..]].concat()),
            None,
            "a KeepAlive"
        );
    }

    /// The entry is written as the reader takes it, within the bytes it is counted at. Turned red by a
    /// header with the mandatory bit, which a peer that knows no such entry ends its attempt for.
    #[test]
    fn the_entry_is_written_as_it_is_read() {
        assert_eq!(LINK_TAG_EXT_HEADER, 0x2c);
        for tag in [NonZeroU32::MIN, NonZeroU32::MAX, TAG.expect("a tag")] {
            let mut out = [0u8; 2 + LINK_TAG_MAX_BYTES];
            let len = crate::tx_buf::over_slice(&mut out, |out| {
                out.bytes(&[0x83, 0x00]);
                out.entry(entry(tag), false);
                Ok(())
            })
            .expect("it fits");
            assert_eq!(said(&out[..len]), Some(tag));
        }
        assert_eq!(LINK_TAG_MAX_BYTES, 6);
    }

    /// The end that dials says its tag on the Init alone until its peer said it back, and takes a peer
    /// that says none until then; after, nothing without it.
    #[test]
    fn a_dialling_end_says_the_tag_once_its_peer_did() {
        let link = LinkTag::<Cell<u64>>::new();
        assert_eq!((link.offered(), link.says()), (None, None));
        assert!(link.takes(None) && !link.takes(TAG));
        link.begins(TAG);
        assert_eq!((link.offered(), link.says()), (TAG, None));
        assert!(link.takes(None) && link.takes(TAG) && !link.takes(OTHER));
        link.heard();
        assert_eq!((link.offered(), link.says()), (TAG, TAG));
        assert!(!link.takes(None) && link.takes(TAG) && !link.takes(OTHER));
        link.opens();
        assert_eq!(link.says(), TAG, "a peer heard to say it is known still");
        link.begins(OTHER);
        assert_eq!((link.offered(), link.says()), (OTHER, None), "another try");
        assert!(link.takes(None) && !link.takes(TAG));
        link.begins(None);
        assert_eq!(link.offered(), None, "no draw, no tag");
    }

    /// The end that listens says the tag from its InitAck on; one whose peer opens the link with none
    /// says none from there on and hears its Close.
    #[test]
    fn a_listening_end_says_the_tag_it_was_told() {
        let link = LinkTag::<Cell<u64>>::new();
        link.answers(TAG);
        assert_eq!((link.offered(), link.says()), (TAG, TAG));
        assert!(link.takes(None) && link.takes(TAG) && !link.takes(OTHER));
        link.heard();
        link.opens();
        assert_eq!(link.says(), TAG);
        assert!(!link.takes(None) && !link.takes(OTHER));

        link.answers(TAG);
        link.opens();
        assert_eq!((link.offered(), link.says()), (None, None));
        assert!(link.takes(None) && !link.takes(TAG));
        link.answers(None);
        assert_eq!((link.offered(), link.says()), (None, None));
        link.answers(TAG);
        link.clear();
        assert_eq!(link.offered(), None);
    }

    /// A source of the draws it is made of, which gives none once they are out.
    struct Draws<'d>(&'d [u64]);

    impl EntropySource for Draws<'_> {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            let (first, rest) = self.0.split_first().ok_or(EntropyUnavailable)?;
            buf.copy_from_slice(&first.to_le_bytes()[..buf.len()]);
            self.0 = rest;
            Ok(())
        }
    }

    /// A draw is a tag in whichever half is not zero; a source that gives none, and a draw of zero,
    /// leave the try without one.
    #[test]
    fn a_tag_is_never_zero() {
        let mut draws = Draws(&[0xffff_ffff_0000_0007, 0x0000_0009_0000_0000, 0]);
        assert_eq!(drawn(&mut draws).map(NonZeroU32::get), Some(7));
        assert_eq!(drawn(&mut draws).map(NonZeroU32::get), Some(9));
        assert_eq!(drawn(&mut draws), None);
        assert_eq!(drawn(&mut draws), None, "the source gives none");
    }
}
