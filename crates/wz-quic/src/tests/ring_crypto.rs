// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The trait over ring; the same watched: which keys it was handed, how many it holds, and a
//! call past which it refuses; and the same with one primitive wrong.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::vec::Vec;

use ring::{aead, hkdf, hmac};

use crate::crypto::{Crypto, Refused, Secret, Tag, IV_LEN, KEY_LEN, MASK_LEN, SAMPLE_LEN, TAG_LEN};

pub struct RingCrypto;

/// A length of HKDF's output, which ring asks for as a type.
struct Bytes(usize);

impl hkdf::KeyType for Bytes {
    fn len(&self) -> usize {
        self.0
    }
}

impl Crypto for RingCrypto {
    type PacketKey = aead::LessSafeKey;
    type HeaderKey = aead::quic::HeaderProtectionKey;

    fn extract(&self, salt: &[u8], input: &[u8]) -> Result<Secret, Refused> {
        // HKDF-Extract is one HMAC, keyed by the salt (RFC 5869, 2.2); ring's own extract keeps
        // its result where it cannot be read.
        let secret = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, salt), input);
        secret.as_ref().try_into().map_err(|_| Refused)
    }

    fn expand(&self, secret: &Secret, info: &[u8], out: &mut [u8]) -> Result<(), Refused> {
        let secret = hkdf::Prk::new_less_safe(hkdf::HKDF_SHA256, secret);
        let info = [info];
        secret
            .expand(&info, Bytes(out.len()))
            .and_then(|bytes| bytes.fill(out))
            .map_err(|_| Refused)
    }

    fn packet_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::PacketKey, Refused> {
        aead::UnboundKey::new(&aead::AES_128_GCM, key)
            .map(aead::LessSafeKey::new)
            .map_err(|_| Refused)
    }

    fn header_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::HeaderKey, Refused> {
        aead::quic::HeaderProtectionKey::new(&aead::quic::AES_128, key).map_err(|_| Refused)
    }

    fn seal(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<(), Refused> {
        let (plaintext, room) = payload.split_at_mut(payload.len() - TAG_LEN);
        let tag = key
            .seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(*nonce),
                aead::Aad::from(header),
                plaintext,
            )
            .map_err(|_| Refused)?;
        room.copy_from_slice(tag.as_ref());
        Ok(())
    }

    fn open(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<Tag, Refused> {
        let opened = key.open_in_place(
            aead::Nonce::assume_unique_for_key(*nonce),
            aead::Aad::from(header),
            payload,
        );
        Ok(if opened.is_ok() {
            Tag::Verified
        } else {
            Tag::Forged
        })
    }

    fn header_mask(
        &self,
        key: &Self::HeaderKey,
        sample: &[u8; SAMPLE_LEN],
    ) -> Result<[u8; MASK_LEN], Refused> {
        key.new_mask(sample).map_err(|_| Refused)
    }
}

/// [`RingCrypto`], watched.
pub struct Watched {
    /// The calls it answers before it refuses every one.
    answers: Cell<usize>,
    /// The key bytes it was handed, in order.
    handed: RefCell<Vec<[u8; KEY_LEN]>>,
    /// The keys it holds: handed over and not yet dropped.
    held: Rc<Cell<usize>>,
}

/// A key of [`Watched`], counted while it is held.
pub struct Held<K> {
    key: K,
    held: Rc<Cell<usize>>,
}

impl<K> Drop for Held<K> {
    fn drop(&mut self) {
        self.held.set(self.held.get() - 1);
    }
}

impl Watched {
    /// A library that answers `calls` calls and refuses the ones after.
    pub fn answering(calls: usize) -> Self {
        Self {
            answers: Cell::new(calls),
            handed: RefCell::new(Vec::new()),
            held: Rc::new(Cell::new(0)),
        }
    }

    /// A library that refuses nothing.
    pub fn willing() -> Self {
        Self::answering(usize::MAX)
    }

    pub fn handed(&self) -> Vec<[u8; KEY_LEN]> {
        self.handed.borrow().clone()
    }

    pub fn held(&self) -> usize {
        self.held.get()
    }

    fn call(&self) -> Result<(), Refused> {
        let left = self.answers.get().checked_sub(1).ok_or(Refused)?;
        self.answers.set(left);
        Ok(())
    }

    fn hold<K>(&self, bytes: &[u8; KEY_LEN], key: K) -> Held<K> {
        self.handed.borrow_mut().push(*bytes);
        self.held.set(self.held.get() + 1);
        Held {
            key,
            held: Rc::clone(&self.held),
        }
    }
}

impl Crypto for Watched {
    type PacketKey = Held<aead::LessSafeKey>;
    type HeaderKey = Held<aead::quic::HeaderProtectionKey>;

    fn extract(&self, salt: &[u8], input: &[u8]) -> Result<Secret, Refused> {
        self.call()?;
        RingCrypto.extract(salt, input)
    }

    fn expand(&self, secret: &Secret, info: &[u8], out: &mut [u8]) -> Result<(), Refused> {
        self.call()?;
        RingCrypto.expand(secret, info, out)
    }

    fn packet_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::PacketKey, Refused> {
        self.call()?;
        Ok(self.hold(key, RingCrypto.packet_key(key)?))
    }

    fn header_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::HeaderKey, Refused> {
        self.call()?;
        Ok(self.hold(key, RingCrypto.header_key(key)?))
    }

    fn seal(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<(), Refused> {
        self.call()?;
        RingCrypto.seal(&key.key, nonce, header, payload)
    }

    fn open(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<Tag, Refused> {
        self.call()?;
        RingCrypto.open(&key.key, nonce, header, payload)
    }

    fn header_mask(
        &self,
        key: &Self::HeaderKey,
        sample: &[u8; SAMPLE_LEN],
    ) -> Result<[u8; MASK_LEN], Refused> {
        self.call()?;
        RingCrypto.header_mask(&key.key, sample)
    }
}

/// The one primitive a [`Faulty`] library answers wrongly.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// HKDF-Expand, one bit of its output.
    Expand,
    /// The seal, one bit of its tag.
    Seal,
    /// The header mask, one bit of the first byte's.
    Mask,
}

/// [`RingCrypto`] with one primitive wrong: what a check of a library must not let pass.
pub struct Faulty(pub Fault);

impl Crypto for Faulty {
    type PacketKey = aead::LessSafeKey;
    type HeaderKey = aead::quic::HeaderProtectionKey;

    fn extract(&self, salt: &[u8], input: &[u8]) -> Result<Secret, Refused> {
        RingCrypto.extract(salt, input)
    }

    fn expand(&self, secret: &Secret, info: &[u8], out: &mut [u8]) -> Result<(), Refused> {
        RingCrypto.expand(secret, info, out)?;
        if self.0 == Fault::Expand {
            out[0] ^= 1;
        }
        Ok(())
    }

    fn packet_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::PacketKey, Refused> {
        RingCrypto.packet_key(key)
    }

    fn header_key(&self, key: &[u8; KEY_LEN]) -> Result<Self::HeaderKey, Refused> {
        RingCrypto.header_key(key)
    }

    fn seal(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<(), Refused> {
        RingCrypto.seal(key, nonce, header, payload)?;
        if self.0 == Fault::Seal {
            payload[payload.len() - 1] ^= 1;
        }
        Ok(())
    }

    fn open(
        &self,
        key: &Self::PacketKey,
        nonce: &[u8; IV_LEN],
        header: &[u8],
        payload: &mut [u8],
    ) -> Result<Tag, Refused> {
        RingCrypto.open(key, nonce, header, payload)
    }

    fn header_mask(
        &self,
        key: &Self::HeaderKey,
        sample: &[u8; SAMPLE_LEN],
    ) -> Result<[u8; MASK_LEN], Refused> {
        let mut mask = RingCrypto.header_mask(key, sample)?;
        if self.0 == Fault::Mask {
            mask[0] ^= 1;
        }
        Ok(mask)
    }
}
