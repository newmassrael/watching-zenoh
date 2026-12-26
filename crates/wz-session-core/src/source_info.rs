// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Who sent a message and which of theirs it is: a source info.
//!
//! The body of the source-info extension, which says its own length
//! (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `z_result_t _z_source_info_decode(_z_source_info_t *info, _z_zbuf_t *zbf) {`):
//!
//! ```text
//! (zid length - 1) << 4 | zid (1 to 16 bytes) | VLE(entity id) | VLE(sequence number)
//! ```
//!
//! That form is the wire's alone. A record's view has judged the body and says its parts, so a
//! source is held as them ([`SourceRef`]): nothing reads the body again, and a holder that keeps a
//! source copies the bytes of its zid and the two numbers. One that names no node is not a value: a
//! message without a source has none.

use core::num::NonZeroU8;

use crate::entity_global_id::EntityGlobalId;
use crate::session_zid::ZID_MAX;
use crate::vle::read_vle_u64;

/// A source info of its own: the zid of the node that sent a message, the entity of the node that
/// did, and the number that entity gave the message (zenoh-pico's `_z_source_info_t`).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SourceInfo {
    /// The zid, and zeros past its end.
    zid: [u8; ZID_MAX],
    /// The entity id and the sequence number, in the order the body says them: its writer lays
    /// them off here.
    numbers: [u32; 2],
    /// The bytes of the zid.
    len: NonZeroU8,
}

impl SourceInfo {
    /// The source info of message `sn` of entity `eid` of the node whose zid is `zid`.
    ///
    /// Panics where `zid` is not 1 to 16 bytes, the lengths the wire has a nibble for.
    pub fn new(zid: &[u8], eid: u32, sn: u32) -> Self {
        assert!(
            (1..=ZID_MAX).contains(&zid.len()),
            "SourceInfo::new requires zid length 1..=16 \
             (zenoh-pico _Z_ID_LENGTH wire constraint)"
        );
        SourceRef::of_parts(zid, eid, sn).to_info()
    }

    /// The source info of a zid held in the sixteen bytes a zenoh id has, as pico's `_z_id_t`
    /// holds one, zero tail included: every byte is kept, so there is no length to refuse.
    pub const fn of_padded(zid: &[u8; ZID_MAX], eid: u32, sn: u32) -> Self {
        const WHOLE: NonZeroU8 = match NonZeroU8::new(ZID_MAX as u8) {
            Some(len) => len,
            None => NonZeroU8::MIN,
        };
        Self {
            zid: *zid,
            numbers: [eid, sn],
            len: WHOLE,
        }
    }

    /// This source info read where it lies.
    #[inline]
    pub fn view(&self) -> SourceRef<'_> {
        SourceRef {
            zid: self.zid(),
            numbers: self.numbers,
        }
    }

    /// The zid's bytes, as [`SourceRef::zid`].
    #[inline]
    pub fn zid(&self) -> &[u8] {
        // `len` is 1 to 16, set where the source was made; read clamped, the lookup has no other
        // arm to link.
        let len = usize::from(self.len.get()).min(ZID_MAX);
        self.zid.get(..len).unwrap_or(&[])
    }

    /// The entity id.
    pub const fn eid(&self) -> u32 {
        self.numbers[0]
    }

    /// The sequence number.
    pub const fn sn(&self) -> u32 {
        self.numbers[1]
    }

    /// The entity id and the sequence number, as the body says them.
    pub(crate) const fn numbers(&self) -> &[u32; 2] {
        &self.numbers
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

/// A source info whose zid is read where it lies: in the frame that brought it, in a
/// [`SourceInfo`], or in the block of a holder that copied it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceRef<'a> {
    /// 1 to 16 bytes.
    zid: &'a [u8],
    /// As [`SourceInfo`]'s.
    numbers: [u32; 2],
}

impl<'a> SourceRef<'a> {
    /// The source the body `bytes` start with says, and the bytes behind it. `None` where they end
    /// before it does, or where a number is no `u32`, which zenoh refuses too. For a reader of bytes
    /// no view has judged.
    // Out of line: every such reader shares this one walk.
    #[inline(never)]
    pub fn read(bytes: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let (head, body) = bytes.split_first()?;
        let (zid, mut rest) = body.split_at_checked((head >> 4) as usize + 1)?;
        let mut numbers = [0; 2];
        for number in &mut numbers {
            let (read, width) = read_vle_u64(rest)?;
            *number = u32::try_from(read).ok()?;
            rest = rest.get(width..)?;
        }
        Some((Self { zid, numbers }, rest))
    }

    /// The source a record's view says, as its read judged it: none of more than an entity id's or
    /// a number's 32 bits, which zenoh refuses too.
    #[inline]
    pub(crate) fn judged(said: &wz_codecs::source_info::SourceInfoView<'a>) -> Option<Self> {
        // One question for both numbers.
        if (said.source.eid | said.sn) > u64::from(u32::MAX) {
            return None;
        }
        Some(Self {
            zid: said.source.zid.into_inner().as_slice(),
            numbers: [said.source.eid as u32, said.sn as u32],
        })
    }

    /// The source message `sn` of entity `eid` has, of the node whose zid is the 1 to 16 bytes
    /// `zid`: what a holder of the three makes of them again.
    #[inline]
    pub const fn of_parts(zid: &'a [u8], eid: u32, sn: u32) -> Self {
        Self {
            zid,
            numbers: [eid, sn],
        }
    }

    /// The zid's bytes: 1 to 16 of them.
    #[inline]
    pub const fn zid(self) -> &'a [u8] {
        self.zid
    }

    /// The entity id.
    #[inline]
    pub const fn eid(self) -> u32 {
        self.numbers[0]
    }

    /// The sequence number.
    #[inline]
    pub const fn sn(self) -> u32 {
        self.numbers[1]
    }

    /// The identity the number is attached to: the node's zid and the entity's id, upstream's
    /// `zenoh/src/api/sample.rs` @ `pub fn source_id(&self) -> &EntityGlobalId {`.
    pub fn source_id(self) -> EntityGlobalId {
        EntityGlobalId::of_source(self.zid, self.eid())
    }

    /// A source info of its own with this source: what a holder that keeps a message past the call
    /// it was lent for makes of it.
    pub fn to_info(self) -> SourceInfo {
        let mut zid = [0; ZID_MAX];
        if let Some(into) = zid.get_mut(..self.zid.len()) {
            into.copy_from_slice(self.zid);
        }
        SourceInfo {
            zid,
            numbers: self.numbers,
            len: NonZeroU8::new(self.zid.len() as u8).unwrap_or(NonZeroU8::MIN),
        }
    }
}

impl core::fmt::Debug for SourceRef<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SourceInfo")
            .field("zid", &self.zid)
            .field("eid", &self.eid())
            .field("sn", &self.sn())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const NUMBERS: [u32; 7] = [0, 7, 0x7f, 0x80, 16_384, u32::MAX >> 4, u32::MAX];

    /// The body the one writer lays for `source`, past the length before it.
    fn body_of(source: SourceRef<'_>) -> Vec<u8> {
        let mut room = [0; 1 + 1 + ZID_MAX + 2 * 5];
        let mut out = crate::lent_layout::Layout::window(&mut room);
        out.source(&source.to_info());
        let len = out.stored().expect("room for the longest");
        room[1..len].to_vec()
    }

    /// A source of every length of zid and of numbers on both sides of a byte more says the parts
    /// it was made of, and reads back from the body written of it with what lies behind it left.
    /// Turned red by a zid's length written as it is and not one less, or by a rest counted without
    /// the second number.
    #[test]
    fn a_source_says_what_it_was_made_of() {
        for len in 1..=16 {
            let zid = &[0xa1; 16][..len];
            for (eid, sn) in NUMBERS.into_iter().zip(NUMBERS.into_iter().rev()) {
                let info = SourceInfo::new(zid, eid, sn);
                assert_eq!((info.zid(), info.eid(), info.sn()), (zid, eid, sn));
                let mut wire = body_of(info.view());
                wire.extend_from_slice(b"behind");
                let (read, rest) = SourceRef::read(&wire).expect("a whole body");
                assert_eq!(rest, b"behind");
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

    /// The body is the wire's: a zid of three bytes under the nibble of two, and each number in its
    /// shortest VLE.
    #[test]
    fn a_source_is_written_as_the_body_of_its_extension() {
        let info = SourceInfo::new(&[0xde, 0xad, 0xbe], 200, 16_384);
        assert_eq!(
            body_of(info.view()),
            [0x20, 0xde, 0xad, 0xbe, 0xc8, 0x01, 0x80, 0x80, 0x01]
        );
    }

    /// A number written by more bytes than it needs, up to the nine a VLE has, is the number, and
    /// the source equals the one written short. Turned red by a walk that stops at the bytes a
    /// `u32` needs.
    #[test]
    fn a_source_of_long_numbers_is_the_one_it_says() {
        let wire = [
            0x00, 0x99, 0x87, 0x80, 0x00, 0x89, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00,
        ];
        let (read, rest) = SourceRef::read(&wire).expect("a whole body");
        assert!(rest.is_empty());
        assert_eq!(read, SourceInfo::new(&[0x99], 7, 9).view());
        assert_eq!(read.to_info(), SourceInfo::new(&[0x99], 7, 9));
    }

    /// A body cut short anywhere is no source, and neither is one whose number is no `u32`: past it
    /// by one bit, or by the top bits of a ninth byte. Turned red by a read that lets either stand.
    #[test]
    fn a_body_cut_short_or_of_a_number_past_a_u32_is_no_source() {
        let whole = body_of(SourceInfo::new(&[0x5a; 4], 200, 16_384).view());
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
