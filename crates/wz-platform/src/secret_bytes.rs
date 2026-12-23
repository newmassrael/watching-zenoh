// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bytes that are a secret, a private key or a pre-shared one: wiped where they lie when their
//! last holder lets go of them, and shown by their length alone.
//!
//! A wipe reaches the block the bytes end in. A copy made on the way there is the maker's to
//! wipe: a buffer that grew, a text the bytes were decoded from.

use alloc::vec::Vec;

// The images whose cores have no compare-and-swap run one thread.
#[cfg(not(target_has_atomic = "ptr"))]
use alloc::rc::Rc as Arc;
#[cfg(target_has_atomic = "ptr")]
use alloc::sync::Arc;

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

/// A secret's bytes, held by each of its clones and wiped as the last of them is dropped: a clone
/// shares the bytes, so no copy of them is made.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretBytes(Arc<WipedBytes>);

impl From<WipedBytes> for SecretBytes {
    fn from(bytes: WipedBytes) -> Self {
        Self(Arc::new(bytes))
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

    /// A clone is the same bytes in the same place, so a secret handed on makes no second copy.
    /// Turned red by a `Clone` that copies the bytes.
    #[test]
    fn a_clone_shares_the_bytes() {
        let secret = SecretBytes::from(b"0badc0de".to_vec());
        let clone = secret.clone();
        assert_eq!(clone, secret);
        assert_eq!(clone.as_ptr(), secret.as_ptr());
        assert_ne!(clone, SecretBytes::from(b"0badc0d3".to_vec()));
        drop(secret);
        assert_eq!(&clone[..], b"0badc0de", "held by the clone");
    }

    /// Turned red by a derived `Debug`.
    #[test]
    fn a_secret_is_shown_by_its_length() {
        let secret = SecretBytes::from(b"0badc0de".to_vec());
        assert_eq!(format!("{secret:?}"), "<8 bytes>");
    }
}
