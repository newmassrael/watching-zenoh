// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bytes that are a secret, a private key or a pre-shared one: wiped where they lie when their
//! holder lets go of them, and shown by their length alone.
//!
//! A wipe reaches the block the bytes end in. A copy made on the way there is the maker's to
//! wipe: a buffer that grew, a text the bytes were decoded from.

use alloc::vec::Vec;

pub use wz_host_sync::wipe_room;

/// Bytes whose block is wiped, all its room, before it is given back: where a secret is written,
/// until it is whole. Bytes pushed past the room the block has move to another, and the old one
/// keeps them, so a writer gives the block its room first.
#[derive(Default, PartialEq, Eq)]
pub struct WipedBytes(Vec<u8>);

impl From<Vec<u8>> for WipedBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl core::ops::Deref for WipedBytes {
    type Target = Vec<u8>;

    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

impl core::ops::DerefMut for WipedBytes {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}

impl Drop for WipedBytes {
    fn drop(&mut self) {
        self.0.clear();
        wipe_room(self.0.spare_capacity_mut());
    }
}

/// `bytes` in a block of their own, of their length; `None` where the heap has no room for it.
pub(crate) fn copy_of(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(bytes.len()).ok()?;
    copy.extend_from_slice(bytes);
    Some(copy)
}

/// A secret's bytes, whole and no longer written, in a block of their holder's own. A copy is wiped
/// as its holder drops it, as the first is. It has no `Clone`, which ends the program where the
/// heap has no room: a copy is asked for with [`Self::try_clone`].
///
/// ```compile_fail,E0277
/// fn copied<T: Clone>() {}
/// copied::<wz_platform::secret_bytes::SecretBytes>();
/// ```
#[derive(PartialEq, Eq)]
pub struct SecretBytes(WipedBytes);

impl SecretBytes {
    /// A copy of the secret; `None` where the heap has no room for it.
    pub fn try_clone(&self) -> Option<Self> {
        copy_of(self).map(Self::from)
    }
}

impl From<WipedBytes> for SecretBytes {
    fn from(bytes: WipedBytes) -> Self {
        Self(bytes)
    }
}

impl From<Vec<u8>> for SecretBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self::from(WipedBytes::from(bytes))
    }
}

impl core::ops::Deref for SecretBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl core::fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "<{} bytes>", self.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    /// A copy is the same secret in a block of its own, which the first's end leaves whole. Turned
    /// red by a `try_clone` that copies fewer bytes, or none.
    #[test]
    fn a_copy_is_the_same_secret_in_its_own_block() {
        let secret = SecretBytes::from(b"0badc0de".to_vec());
        let copy = secret.try_clone().expect("the heap has room");
        assert_eq!(copy, secret);
        assert_ne!(copy.as_ptr(), secret.as_ptr());
        assert_ne!(copy, SecretBytes::from(b"0badc0d3".to_vec()));
        drop(secret);
        assert_eq!(&copy[..], b"0badc0de", "held by the copy");
    }

    /// Turned red by a derived `Debug`.
    #[test]
    fn a_secret_is_shown_by_its_length() {
        let secret = SecretBytes::from(b"0badc0de".to_vec());
        assert_eq!(format!("{secret:?}"), "<8 bytes>");
    }
}
