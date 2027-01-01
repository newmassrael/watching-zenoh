// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The zid a session stands on, as a value that is a zid by construction.
//!
//! The INIT `cbyte` carries a zid's length as `len - 1` in four bits, so a
//! session's own zid is one to sixteen bytes. Upstream holds the same bound in
//! its type: `ZenohIdProto` is at most sixteen bytes
//! (`commons/zenoh-protocol/src/core/mod.rs` @ `pub const MAX_SIZE: usize = 16;`)
//! and its conversions from bytes refuse anything longer, and zero: the id is a
//! non-zero `u128`, so a decoder reading one from the wire refuses bytes that
//! spell zero (`commons/zenoh-codec/src/core/zenohid.rs` @
//! `ZenohIdProto::try_from(&id[..size]).map_err(|_| DidntRead)`). A
//! [`crate::session_zid::SessionZid`] is refused once, where it is made, so the session and
//! everything that names an entity by a zid read a value that cannot be out of
//! range or name no node.
//!
//! No allocation and no feature gate: the fixed-memory profile keeps the same
//! sixteen bytes in the session's own storage.

/// The longest zid on the wire, in bytes.
pub const ZID_MAX: usize = 16;

/// A zid: one to [`ZID_MAX`] bytes, not all zero, as the handshake sends it.
///
/// Held as its sixteen bytes, zero-padded, and nothing beside them: its length is
/// where its last non-zero byte is, read when it is asked for, as zenoh's
/// `ZenohIdProto::size` and zenoh-pico's `_z_id_len` read it. So bytes that
/// differ by trailing zeros are one zid, and no zid goes on the wire with one.
///
/// It reads as the bytes up to that one (`Deref<Target = [u8]>`), so a caller
/// that passes a zid on as `&[u8]` needs no conversion.
///
/// Zids are ordered as their sixteen bytes are, the first of them first: an order of the zids
/// alone, which no table that holds them moves.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionZid {
    bytes: [u8; ZID_MAX],
}

/// Why bytes are not a [`SessionZid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZidError {
    /// A length outside `1..=16`.
    LengthOutOfRange {
        /// The length that was offered.
        len: usize,
    },
    /// Every byte is zero, which is the id `0`, and no node is.
    AllZero {
        /// The length that was offered.
        len: usize,
    },
}

impl core::fmt::Display for ZidError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::LengthOutOfRange { len } => write!(
                f,
                "a zid is 1 to {ZID_MAX} bytes on the wire, and this one is {len}"
            ),
            Self::AllZero { len } => {
                write!(f, "a zid is not zero, and these {len} bytes are all zero")
            }
        }
    }
}

impl SessionZid {
    /// The zid `src` spells, or the refusal when it is not one to [`ZID_MAX`]
    /// bytes long or its bytes are all zero.
    // Out of line: each reader of a zid off the wire or the API inlined the copy and the check.
    #[inline(never)]
    pub fn new(src: &[u8]) -> Result<Self, ZidError> {
        let len = src.len();
        let mut bytes = [0; ZID_MAX];
        let Some(held) = bytes.get_mut(..len).filter(|held| !held.is_empty()) else {
            return Err(ZidError::LengthOutOfRange { len });
        };
        held.copy_from_slice(src);
        if u128::from_le_bytes(bytes) == 0 {
            return Err(ZidError::AllZero { len });
        }
        Ok(Self { bytes })
    }

    /// The zid of an array whose length is checked when the build is made: an
    /// array of no bytes or of more than [`ZID_MAX`] does not compile, and nor
    /// does a constant of bytes all zero, which the assertion below stops when
    /// the build evaluates it.
    ///
    /// A `const fn` for the constants that name a zid; a zid read at run time is
    /// made by [`Self::new`].
    pub const fn from_array<const N: usize>(src: [u8; N]) -> Self {
        const { assert!(N <= ZID_MAX, "a zid is at most sixteen bytes") };
        let mut bytes = [0; ZID_MAX];
        if let Some(held) = bytes.first_chunk_mut::<N>() {
            *held = src;
        }
        assert!(u128::from_le_bytes(bytes) != 0, "a zid is not zero");
        Self { bytes }
    }

    /// The zid zero-padded to [`ZID_MAX`] bytes: the form a C ABI's `z_id_t` holds.
    // Out of line: every door and view that says a zid in that form inlined the copy.
    #[inline(never)]
    pub fn to_padded(&self) -> [u8; ZID_MAX] {
        self.bytes
    }

    /// [`Self::to_padded`] in line, for the one door whose whole work is this copy: a session's own
    /// zid asked of it.
    #[inline(always)]
    pub const fn into_padded(self) -> [u8; ZID_MAX] {
        self.bytes
    }

    /// The zid `padded` is the padded form of ([`Self::to_padded`]), none for zeros: what keeps a zid or
    /// none in a zid's sixteen bytes reads it by.
    #[inline(always)]
    pub const fn of_padded(padded: [u8; ZID_MAX]) -> Option<Self> {
        if u128::from_le_bytes(padded) == 0 {
            return None;
        }
        Some(Self { bytes: padded })
    }

    /// [`Self::to_padded`] lent: the form a set of nodes is asked about a session's own node in
    /// (`peer_target::names_node`), which counts no zeros and cuts none.
    #[inline(always)]
    pub const fn padded(&self) -> &[u8; ZID_MAX] {
        &self.bytes
    }

    /// The bytes the handshake sends.
    pub fn as_slice(&self) -> &[u8] {
        let zeros = u128::from_le_bytes(self.bytes).leading_zeros() / u8::BITS;
        self.bytes
            .get(..ZID_MAX.saturating_sub(zeros as usize))
            .unwrap_or(&self.bytes)
    }

    /// [`Self::as_slice`] in a body of its own, for a reader off the way of a message: the count of
    /// the zeros is in the image once for all of them.
    #[cold]
    #[inline(never)]
    pub fn as_slice_apart(&self) -> &[u8] {
        self.as_slice()
    }
}

impl core::ops::Deref for SessionZid {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl AsRef<[u8]> for SessionZid {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl core::fmt::Debug for SessionZid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("SessionZid").field(&self.as_slice()).finish()
    }
}

impl TryFrom<&[u8]> for SessionZid {
    type Error = ZidError;

    fn try_from(src: &[u8]) -> Result<Self, ZidError> {
        Self::new(src)
    }
}

impl<const N: usize> From<[u8; N]> for SessionZid {
    fn from(src: [u8; N]) -> Self {
        Self::from_array(src)
    }
}

impl PartialEq<[u8]> for SessionZid {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[u8]> for SessionZid {
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for SessionZid {
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(feature = "alloc")]
impl PartialEq<alloc::vec::Vec<u8>> for SessionZid {
    fn eq(&self, other: &alloc::vec::Vec<u8>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

#[cfg(test)]
mod tests {
    use super::{SessionZid, ZidError, ZID_MAX};

    /// A zid ends at its last non-zero byte, whatever comes before it, and bytes that are no zid
    /// are refused with the length given. Turned red by a length kept as given, or by one that
    /// ends at a zero byte before the last non-zero one.
    #[test]
    fn a_zid_ends_at_its_last_non_zero_byte() {
        let read = |src: &[u8]| {
            SessionZid::new(src).map(|zid| {
                assert_eq!(zid.as_slice_apart(), zid.as_slice());
                zid.as_slice().to_vec()
            })
        };
        assert_eq!(read(&[0x11, 0, 0, 0]), Ok([0x11].to_vec()));
        assert_eq!(
            read(&[0, 0x22, 0, 0x33, 0]),
            Ok([0, 0x22, 0, 0x33].to_vec())
        );
        assert_eq!(read(&[0x44; ZID_MAX]), Ok([0x44; ZID_MAX].to_vec()));
        assert_eq!(read(&[0; 4]), Err(ZidError::AllZero { len: 4 }));
        let mut long = [0u8; ZID_MAX + 1];
        long[0] = 0x55;
        assert_eq!(read(&long), Err(ZidError::LengthOutOfRange { len: 17 }));
    }

    /// Bytes that differ by trailing zeros alone are one zid, as they are one id in zenoh, and
    /// the value is its sixteen bytes and no more. Turned red by a length held beside them.
    #[test]
    fn bytes_that_differ_by_trailing_zeros_are_one_zid() {
        let short = SessionZid::new(&[0x01]).expect("a zid");
        let long = SessionZid::new(&[0x01, 0]).expect("a zid");
        assert_eq!(short, long);
        assert_eq!(long, SessionZid::from_array([0x01, 0, 0]));
        assert_eq!(long.len(), 1);
        assert_eq!(core::mem::size_of::<SessionZid>(), ZID_MAX);
    }

    #[test]
    fn one_to_sixteen_bytes_are_a_zid_and_zero_or_seventeen_are_refused() {
        assert_eq!(
            SessionZid::new(&[]),
            Err(ZidError::LengthOutOfRange { len: 0 })
        );
        assert_eq!(
            SessionZid::new(&[0x11; ZID_MAX + 1]),
            Err(ZidError::LengthOutOfRange { len: 17 })
        );
        let one = SessionZid::new(&[0xa1]).expect("one byte is a zid");
        assert_eq!(one.as_slice(), &[0xa1]);
        let sixteen = SessionZid::new(&[0xb2; ZID_MAX]).expect("sixteen bytes are a zid");
        assert_eq!(sixteen.as_slice(), &[0xb2; ZID_MAX]);
    }

    #[test]
    fn a_zid_reads_as_exactly_the_bytes_it_was_made_from() {
        let zid = SessionZid::from([0x01, 0x02, 0x03, 0x04]);
        assert_eq!(zid.len(), 4);
        assert_eq!(&zid[..], &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(zid, [0x01, 0x02, 0x03, 0x04]);
        assert_eq!(SessionZid::try_from(&[0x01, 0x02, 0x03, 0x04][..]), Ok(zid));
        let mut padded = [0u8; ZID_MAX];
        padded[..4].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(zid.to_padded(), padded);
        assert_eq!(zid.into_padded(), padded);
        assert_eq!(zid.padded(), &padded);
        // A shorter prefix of the same bytes is another zid.
        assert_ne!(zid, SessionZid::from([0x01, 0x02, 0x03]));
    }

    /// Zero is no node's id, at any length, and one non-zero byte anywhere makes the bytes a
    /// zid: the trailing zeros of a zid are part of how it is written, not a refusal.
    #[test]
    fn bytes_that_are_all_zero_are_refused_and_one_non_zero_byte_is_a_zid() {
        assert_eq!(SessionZid::new(&[0]), Err(ZidError::AllZero { len: 1 }));
        assert_eq!(
            SessionZid::new(&[0; ZID_MAX]),
            Err(ZidError::AllZero { len: 16 })
        );
        assert!(SessionZid::new(&[0, 0, 0, 0x01]).is_ok());
        assert!(SessionZid::new(&[0x01, 0, 0, 0]).is_ok());
    }

    /// The constant's zid and the run-time zid of the same bytes are one value.
    #[test]
    fn an_array_and_a_slice_of_the_same_bytes_make_the_same_zid() {
        const ONE: SessionZid = SessionZid::from_array([0x01]);
        const LAST_SET: SessionZid = SessionZid::from_array([0, 0, 0, 0x7f]);
        const FULL: SessionZid = SessionZid::from_array([0xc3; ZID_MAX]);
        assert_eq!(SessionZid::new(&[0x01]), Ok(ONE));
        assert_eq!(SessionZid::new(&[0, 0, 0, 0x7f]), Ok(LAST_SET));
        assert_eq!(SessionZid::new(&[0xc3; ZID_MAX]), Ok(FULL));
        assert_eq!(LAST_SET.as_slice(), &[0, 0, 0, 0x7f]);
    }

    #[test]
    fn the_refusal_names_the_length_it_refused() {
        let text = std::format!("{}", ZidError::LengthOutOfRange { len: 17 });
        assert!(text.contains("17"), "{text}");
        let text = std::format!("{}", ZidError::AllZero { len: 4 });
        assert!(text.contains("zero") && text.contains('4'), "{text}");
    }
}
