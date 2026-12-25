// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Who sent a message and which of theirs it is: a source info, as the bytes the wire writes one
//! by.
//!
//! Both forms are the body of the source-info extension, which says its own length
//! (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `z_result_t _z_source_info_decode(_z_source_info_t *info, _z_zbuf_t *zbf) {`):
//!
//! ```text
//! (zid length - 1) << 4 | zid (1 to 16 bytes) | VLE(entity id) | VLE(sequence number)
//! ```
//!
//! So a source read off a frame is those bytes ([`SourceRef`]), a holder that keeps it copies one
//! run, and a message that states it writes that run back. One that names no node is not a value: a
//! message without a source has none.

use core::num::NonZeroU8;

use wz_codecs::vle::{encode_zint_out, VLE_LEN};

use crate::entity_global_id::EntityGlobalId;
use crate::session_zid::ZID_MAX;
use crate::vle::read_vle_u64;

/// The most bytes a [`u32`] takes as a VLE.
const NUMBER_BYTES: usize = 5;

/// The most bytes a source info of this crate's own writing has.
const WIRE_BYTES: usize = 1 + ZID_MAX + 2 * NUMBER_BYTES;

/// The bytes a zid has under `head`, the first byte of a body: one to sixteen, the length being
/// four bits, one less than it is.
const fn zid_len(head: u8) -> usize {
    (head >> 4) as usize + 1
}

/// A source info of its own: the zid of the node that sent a message, the entity of the node that
/// did, and the number that entity gave the message (zenoh-pico's `_z_source_info_t`).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SourceInfo {
    /// The body, the shortest VLEs written, and zeros past its end: with room for the longest VLE
    /// where the last number starts, which is what the one encoder writes to.
    wire: [u8; WIRE_BYTES - NUMBER_BYTES + VLE_LEN],
    /// The bytes of the body.
    len: NonZeroU8,
}

impl SourceInfo {
    /// The most bytes the body of one has, for a holder that keeps room for the source of a message
    /// not numbered yet.
    pub const MAX_BYTES: usize = WIRE_BYTES;

    /// The source info of message `sn` of entity `eid` of the node whose zid is `zid`.
    ///
    /// Panics where `zid` is not 1 to 16 bytes, the lengths the wire has a nibble for.
    pub fn new(zid: &[u8], eid: u32, sn: u32) -> Self {
        assert!(
            (1..=ZID_MAX).contains(&zid.len()),
            "SourceInfo::new requires zid length 1..=16 \
             (zenoh-pico _Z_ID_LENGTH wire constraint)"
        );
        Self::laid(zid, eid, sn)
    }

    /// The source info of a zid held in the sixteen bytes a zenoh id has, as pico's `_z_id_t`
    /// holds one, zero tail included: every byte is kept, so there is no length to refuse.
    pub fn of_padded(zid: &[u8; 16], eid: u32, sn: u32) -> Self {
        Self::laid(zid, eid, sn)
    }

    /// The body of a source whose zid is `zid`, 1 to 16 bytes, and zeros behind.
    // Out of line: every source this process states is written by this one body.
    #[inline(never)]
    fn laid(zid: &[u8], eid: u32, sn: u32) -> Self {
        let mut wire = [0; WIRE_BYTES - NUMBER_BYTES + VLE_LEN];
        let mut len = 1;
        if let Some((head, body)) = wire.split_first_mut() {
            *head = (zid.len() as u8).wrapping_sub(1).wrapping_shl(4);
            if let Some(into) = body.get_mut(..zid.len()) {
                into.copy_from_slice(zid);
                len = zid.len().saturating_add(1);
            }
        }
        for number in [eid, sn] {
            if let Some(into) = wire.get_mut(len..).and_then(<[u8]>::first_chunk_mut) {
                len = len.saturating_add(encode_zint_out(into, number.into()));
            }
        }
        Self {
            wire,
            len: NonZeroU8::new(len as u8).unwrap_or(NonZeroU8::MIN),
        }
    }

    /// This source info read where it lies.
    #[inline]
    pub fn view(&self) -> SourceRef<'_> {
        // SAFETY: `laid` wrote a body of that many of the bytes.
        unsafe { SourceRef::kept(self.wire.get_unchecked(..usize::from(self.len.get()))) }
    }

    /// The zid's bytes, as [`SourceRef::zid`].
    pub fn zid(&self) -> &[u8] {
        self.view().zid()
    }

    /// The entity id.
    pub fn eid(&self) -> u32 {
        self.view().eid()
    }

    /// The sequence number.
    pub fn sn(&self) -> u32 {
        self.view().sn()
    }

    /// The identity the sequence number is attached to, as [`SourceRef::source_id`].
    pub fn source_id(&self) -> EntityGlobalId {
        self.view().source_id()
    }
}

impl core::fmt::Debug for SourceInfo {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.view().fmt(f)
    }
}

/// A source info read where its bytes lie: in the frame that brought it, in a [`SourceInfo`], or
/// in the block of a holder that copied them ([`Self::bytes`]).
#[derive(Clone, Copy)]
pub struct SourceRef<'a> {
    /// A whole body and nothing behind it, whose two numbers are each a `u32`.
    bytes: &'a [u8],
}

/// What a run of bytes says as the body of a source: neither number where it is none.
struct Said<'a> {
    /// The body, which the run starts with.
    source: Option<SourceRef<'a>>,
    eid: u32,
    sn: u32,
}

/// The source the body `bytes` start with says, with its numbers: none where they end before it does,
/// or where a number is no `u32`, which zenoh refuses too.
// Out of line: the read of a body and the readers of its numbers share this one walk.
#[inline(never)]
fn said(bytes: &[u8]) -> Said<'_> {
    let walk = || {
        let mut len = zid_len(*bytes.first()?).saturating_add(1);
        let mut numbers = [0; 2];
        for number in &mut numbers {
            let (read, width) = read_vle_u64(bytes.get(len..)?)?;
            len = len.saturating_add(width);
            *number = u32::try_from(read).ok()?;
        }
        let [eid, sn] = numbers;
        let bytes = bytes.get(..len)?;
        Some((SourceRef { bytes }, eid, sn))
    };
    match walk() {
        Some((source, eid, sn)) => Said {
            source: Some(source),
            eid,
            sn,
        },
        None => Said {
            source: None,
            eid: 0,
            sn: 0,
        },
    }
}

impl<'a> SourceRef<'a> {
    /// The source the body `bytes` start with says. `None` where they end before it does, or where
    /// one of its numbers is no `u32`.
    #[inline]
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        said(bytes).source
    }

    /// The source whose bytes ([`Self::bytes`]) `bytes` are a copy of.
    ///
    /// # Safety
    /// They are a copy of a source's, whole.
    #[inline]
    pub const unsafe fn kept(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// The zid's bytes: 1 to 16 of them.
    #[inline]
    pub fn zid(self) -> &'a [u8] {
        // SAFETY: a body is its first byte and, behind it, as many bytes of a zid as that says.
        unsafe {
            let len = zid_len(*self.bytes.get_unchecked(0));
            self.bytes.get_unchecked(1..=len)
        }
    }

    /// The entity id and the sequence number, read together.
    #[inline]
    pub fn eid_and_sn(self) -> (u32, u32) {
        let Said { eid, sn, .. } = said(self.bytes);
        (eid, sn)
    }

    /// The identity the sequence number is attached to ([`Self::source_id`]), and the number, read
    /// together.
    pub fn id_and_sn(self) -> (EntityGlobalId, u32) {
        let (eid, sn) = self.eid_and_sn();
        (EntityGlobalId::of_source(self.zid(), eid), sn)
    }

    /// The entity id.
    pub fn eid(self) -> u32 {
        self.eid_and_sn().0
    }

    /// The sequence number.
    pub fn sn(self) -> u32 {
        self.eid_and_sn().1
    }

    /// The whole body: what a holder copies to keep the source ([`Self::kept`]), and what a
    /// message that states it writes behind their count.
    #[inline]
    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    /// The identity the number is attached to: the node's zid and the entity's id, upstream's
    /// `zenoh/src/api/sample.rs` @ `pub fn source_id(&self) -> &EntityGlobalId {`.
    pub fn source_id(self) -> EntityGlobalId {
        self.id_and_sn().0
    }

    /// A source info of its own with this source: what a holder that keeps a message past the call
    /// it was lent for makes of it.
    pub fn to_info(self) -> SourceInfo {
        let (eid, sn) = self.eid_and_sn();
        SourceInfo::laid(self.zid(), eid, sn)
    }
}

/// By what they say: the wire may write one number by more bytes than it needs.
impl PartialEq for SourceRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.zid() == other.zid() && self.eid_and_sn() == other.eid_and_sn()
    }
}

impl Eq for SourceRef<'_> {}

impl core::hash::Hash for SourceRef<'_> {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        (self.zid(), self.eid_and_sn()).hash(state);
    }
}

impl core::fmt::Debug for SourceRef<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (eid, sn) = self.eid_and_sn();
        f.debug_struct("SourceInfo")
            .field("zid", &self.zid())
            .field("eid", &eid)
            .field("sn", &sn)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const NUMBERS: [u32; 7] = [0, 7, 0x7f, 0x80, 16_384, u32::MAX >> 4, u32::MAX];

    /// A source of every length of zid and of numbers on both sides of a byte more says the parts
    /// it was made of, and reads back from its bytes with what lies behind them left. Turned red by
    /// a zid's length laid as it is and not one less, by a flag on a number's last byte, or by an
    /// end counted without the second number.
    #[test]
    fn a_source_says_what_it_was_made_of() {
        for len in 1..=16 {
            let zid = &[0xa1; 16][..len];
            for (eid, sn) in NUMBERS.into_iter().zip(NUMBERS.into_iter().rev()) {
                let info = SourceInfo::new(zid, eid, sn);
                assert_eq!((info.zid(), info.eid(), info.sn()), (zid, eid, sn));
                let mut wire = info.view().bytes().to_vec();
                wire.extend_from_slice(b"behind");
                let read = SourceRef::read(&wire).expect("a whole body");
                assert_eq!(read.bytes(), info.view().bytes());
                assert_eq!(read, info.view());
                assert_eq!(read.to_info(), info);
                assert_eq!(
                    read.zid().as_ptr(),
                    wire[1..].as_ptr(),
                    "read where it lies"
                );
            }
        }
    }

    /// The bytes are the wire's: a zid of three bytes under the nibble of two, and each number in
    /// its shortest VLE.
    #[test]
    fn a_source_is_the_body_of_its_extension() {
        let info = SourceInfo::new(&[0xde, 0xad, 0xbe], 200, 16_384);
        assert_eq!(
            info.view().bytes(),
            [0x20, 0xde, 0xad, 0xbe, 0xc8, 0x01, 0x80, 0x80, 0x01]
        );
    }

    /// A number written by more bytes than it needs, up to the nine a VLE has, is the number: the
    /// source equals the one written short, its bytes are the ones it came by, and a copy of them
    /// reads the same. Turned red by a walk that stops at the bytes a `u32` needs.
    #[test]
    fn a_source_of_long_numbers_is_the_one_it_says() {
        let wire = [
            0x00, 0x99, 0x87, 0x80, 0x00, 0x89, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00,
        ];
        let read = SourceRef::read(&wire).expect("a whole body");
        assert_eq!((read.zid(), read.eid_and_sn()), (&[0x99][..], (7, 9)));
        assert_eq!(read.bytes(), wire);
        assert_eq!(read, SourceInfo::new(&[0x99], 7, 9).view());
        assert_eq!(read.to_info(), SourceInfo::new(&[0x99], 7, 9));
        let kept: Vec<u8> = read.bytes().to_vec();
        // SAFETY: a copy of a source's bytes.
        assert_eq!(unsafe { SourceRef::kept(&kept) }, read);
    }

    /// A body cut short anywhere is no source, and neither is one whose number is no `u32`: past it
    /// by one bit, or by the top bits of a ninth byte. Turned red by a read that lets either stand.
    #[test]
    fn a_body_cut_short_or_of_a_number_past_a_u32_is_no_source() {
        let whole = SourceInfo::new(&[0x5a; 4], 200, 16_384);
        let whole = whole.view().bytes();
        for len in 0..whole.len() {
            assert!(SourceRef::read(&whole[..len]).is_none(), "{len} bytes");
        }
        for past in [
            &[0x80, 0x80, 0x80, 0x80, 0x10][..],
            &[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80][..],
        ] {
            let sn_past = [&[0x00, 0x99, 0x07][..], past].concat();
            let eid_past = [&[0x00, 0x99][..], past, &[0x07]].concat();
            assert!(SourceRef::read(&sn_past).is_none(), "{past:x?}");
            assert!(SourceRef::read(&eid_past).is_none(), "{past:x?}");
        }
    }

    /// Two zids, one the start of the other, are two nodes, whatever stands behind the short one.
    #[test]
    fn a_zid_that_starts_another_is_not_it() {
        let short = SourceInfo::new(&[0xaa, 0xbb], 7, 42);
        assert_ne!(short, SourceInfo::new(&[0xaa, 0xbb, 0x00], 7, 42));
        assert_ne!(
            short.view(),
            SourceInfo::new(&[0xaa, 0xbb, 0x07], 42, 0).view()
        );
    }

    /// Turned red by a padded constructor that keeps a length other than the sixteen bytes it
    /// is given, which `new` keeps for the same bytes.
    #[test]
    fn a_padded_zid_is_kept_as_its_sixteen_bytes() {
        let mut zid = [0u8; 16];
        zid[..3].copy_from_slice(&[0xa1, 0xa2, 0xa3]);
        let padded = SourceInfo::of_padded(&zid, 7, 42);
        assert_eq!(padded, SourceInfo::new(&zid, 7, 42));
        assert_eq!(padded.zid(), &zid[..]);
    }

    #[test]
    #[should_panic(expected = "SourceInfo::new requires zid length 1..=16")]
    fn a_source_of_no_zid_is_not_made() {
        let _ = SourceInfo::new(&[], 0, 0);
    }

    #[test]
    #[should_panic(expected = "SourceInfo::new requires zid length 1..=16")]
    fn a_source_of_a_zid_past_sixteen_bytes_is_not_made() {
        let _ = SourceInfo::new(&[0u8; 17], 0, 0);
    }
}
