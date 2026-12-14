// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The outbound frame buffer seam (ARCHITECTURE section 9.1).
//!
//! Section 9.1 says the codec "writes directly into a pool slot" and the link
//! then sends that slot, with no intermediate copy. The encoders in
//! `crate::frame_encode` were written against `VecSink` over a growable
//! `Vec<u8>`, so every outgoing frame (or every batch, on the batching path)
//! allocated a vector of its own and nothing could hand them a slot. This
//! module is the place the destination is chosen from:
//!
//! * [`TxBuf`] is what an encoder needs of its destination: how much is
//!   written, a way to roll a partial encode back, the written bytes (which
//!   is all a link's `send_blocking` takes), and an append that may refuse.
//! * `Vec<u8>` implements it and never refuses, so the heap path is the same
//!   bytes it always was.
//! * [`SliceTxBuf`] implements it over a borrowed fixed slice and refuses with
//!   [`CodecError::BufferOverflow`] when a write would pass the end. A pool
//!   slot's storage is such a slice, and so is any static MCU frame buffer.
//! * [`TxSink`] adapts any `TxBuf` to the codec's [`SceSink`], so the body
//!   encoders (`push_body` and its siblings) are written once against one
//!   concrete sink type instead of one per destination.
//! * [`WireWrite`] writes one message into the sink, as the writer a send hands
//!   its dispatch, and the count of what it writes is the length a send asks
//!   its link to lend. They are the codec's, in a submodule of their own that
//!   the size ledger places with the codec, and are re-exported here.
//!
//! In a build that lends a slot (`transport-tx-lend`) the encoders take
//! [`EncodeBuf`], one handle over the closed set of buffers the build writes
//! into, so the choice of destination does not multiply their instantiations,
//! the MCU profile does not carry a copy of the framing code per buffer type,
//! and no write goes through a table of function pointers. A build that never
//! lends names the vector itself instead: the sink then cannot refuse a write
//! and the encoders are as small as they were over `VecSink`.
//!
//! The targets are spelled out in full: this page's text is merged with the
//! outer doc on `pub mod tx_buf;` and the merged text resolves its relative
//! links from the crate root, so a bare name would not be found.
//!
//! [`TxBuf`]: crate::tx_buf::TxBuf
//! [`SliceTxBuf`]: crate::tx_buf::SliceTxBuf
//! [`TxSink`]: crate::tx_buf::TxSink
//! [`EncodeBuf`]: crate::tx_buf::EncodeBuf
//! [`WireWrite`]: crate::tx_buf::WireWrite
//! [`CodecError::BufferOverflow`]: sce_forge_runtime::codec::CodecError::BufferOverflow
//! [`SceSink`]: sce_forge_runtime::codec::SceSink

use sce_forge_runtime::codec::{CodecError, SceSink};

mod encode;

#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
pub use encode::{encoded_len, try_encoded_len};
pub use encode::{kept_body, write_body_into};
pub use encode::{wire_body, WireWrite};

/// What an outbound frame encoder needs of the place it writes to.
pub trait TxBuf {
    /// What a write this buffer refuses is refused with: [`CodecError`] for a buffer whose room
    /// runs out. A sink over the buffer answers the same error ([`TxSink`]), so the type of a
    /// destination says whether a frame written into it can be refused.
    type Error: core::fmt::Debug;

    /// Bytes written so far.
    fn len(&self) -> usize;

    /// Nothing written yet. An empty buffer is "no frame open" to the batching
    /// writer.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes written so far: what the link is handed.
    fn as_slice(&self) -> &[u8];

    /// Keep only the first `len` bytes. A `len` at or past the current length
    /// changes nothing (the contract of `Vec::truncate`). The batching writer
    /// uses it to roll back a message that did not fit the open frame.
    fn truncate(&mut self, len: usize);

    /// Append `bytes`. A growable buffer always succeeds; a fixed one returns
    /// [`CodecError::BufferOverflow`] and leaves its length as it was.
    fn append(&mut self, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Append one byte.
    fn append_byte(&mut self, byte: u8) -> Result<(), Self::Error> {
        self.append(&[byte])
    }

    /// Take the next `n` bytes as a window the caller fills: the length grows by `n` and the
    /// caller must write all of them. A writer that knows how long its message is checks the
    /// room once and stores each byte where it goes, where [`Self::append_byte`] checks it and
    /// is called through the trait object at every byte.
    ///
    /// `Ok(None)` means this buffer does not hand windows out and nothing was taken; the writer
    /// appends instead. [`CodecError::BufferOverflow`] means the `n` bytes do not fit, and the
    /// length is as it was, as for [`Self::append`].
    fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, Self::Error> {
        let _ = n;
        Ok(None)
    }

    /// Take all the room left as a window the caller fills from its front, the length grown to
    /// the buffer's end; the caller then gives back what it did not fill with [`Self::truncate`].
    /// A writer that does not know its message's length writes it in one pass and has it where
    /// it stopped. `None` for a buffer with no end of its own (a vector grows) or that hands out
    /// no window: nothing was taken, and the writer measures and [`Self::reserve`]s instead.
    fn reserve_rest(&mut self) -> Option<&mut [u8]> {
        None
    }

    /// Lay a message into the room the buffer has left, where its bytes stay: `lay` fills the room
    /// from its front and answers where the message ends in it, which the buffer then holds, or
    /// `None` for a message the room does not hold. Whether it was laid: here never, as a buffer
    /// that hands out none of its storage has no room to lay in, and `lay` is not called.
    fn lay_rest(&mut self, lay: impl FnOnce(&mut [u8]) -> Option<usize>) -> bool
    where
        Self: Sized,
    {
        let _ = lay;
        false
    }
}

#[cfg(feature = "alloc")]
impl TxBuf for alloc::vec::Vec<u8> {
    type Error = CodecError;

    fn len(&self) -> usize {
        alloc::vec::Vec::len(self)
    }

    fn as_slice(&self) -> &[u8] {
        self
    }

    fn truncate(&mut self, len: usize) {
        alloc::vec::Vec::truncate(self, len);
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.extend_from_slice(bytes);
        Ok(())
    }

    fn append_byte(&mut self, byte: u8) -> Result<(), CodecError> {
        self.push(byte);
        Ok(())
    }

    fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, CodecError> {
        let at = alloc::vec::Vec::len(self);
        self.resize(at.saturating_add(n), 0);
        Ok(self.get_mut(at..))
    }
}

/// A [`TxBuf`] over a borrowed fixed slice: a pool slot's storage, or a static
/// frame buffer. It never allocates, and a write that would pass the end is
/// refused whole, so the bytes already written stay a valid prefix.
#[derive(Debug)]
pub struct SliceTxBuf<'a> {
    storage: &'a mut [u8],
    len: usize,
}

impl<'a> SliceTxBuf<'a> {
    /// Wrap `storage` with nothing written.
    pub fn new(storage: &'a mut [u8]) -> Self {
        Self { storage, len: 0 }
    }

    /// The most this buffer can hold.
    pub fn capacity(&self) -> usize {
        self.storage.len()
    }

    /// Room left.
    pub fn remaining(&self) -> usize {
        self.storage.len().saturating_sub(self.len)
    }

    /// Hold the buffer to `end` bytes: a write that would carry it past `end` is refused as one
    /// past the storage is, before a byte of it is copied, so a frame budget smaller than the
    /// storage is the buffer's own end. Storage shorter than `end` keeps its end, and the bytes
    /// already written are never cut.
    pub fn hold_to(&mut self, end: usize) {
        let storage = core::mem::take(&mut self.storage);
        let end = core::cmp::min(core::cmp::max(end, self.len), storage.len());
        self.storage = storage.split_at_mut(end).0;
    }
}

impl TxBuf for SliceTxBuf<'_> {
    type Error = CodecError;

    fn len(&self) -> usize {
        self.len
    }

    fn as_slice(&self) -> &[u8] {
        slice_written(self.storage, self.len)
    }

    fn truncate(&mut self, len: usize) {
        slice_truncate(&mut self.len, len);
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        slice_append(self.storage, &mut self.len, bytes)
    }

    fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, CodecError> {
        slice_reserve(self.storage, &mut self.len, n)
    }

    fn reserve_rest(&mut self) -> Option<&mut [u8]> {
        slice_reserve_rest(self.storage, &mut self.len)
    }
}

// The bodies of a slice buffer's writes, over its storage and its length apart, so a slice buffer
// and the encoders' handle on one ([`EncodeBuf`]) write through the same code.

/// The bytes written: `len` only moves to the end of a window found in `storage`.
fn slice_written(storage: &[u8], len: usize) -> &[u8] {
    storage.get(..len).unwrap_or_default()
}

fn slice_truncate(len: &mut usize, to: usize) {
    if to < *len {
        *len = to;
    }
}

fn slice_append(storage: &mut [u8], len: &mut usize, bytes: &[u8]) -> Result<(), CodecError> {
    // A write past the end finds no window, and is refused whole.
    // A sum past `usize` would wrap below `len`, which names no window: refused all the same.
    let end = len.wrapping_add(bytes.len());
    let into = storage
        .get_mut(*len..end)
        .ok_or(CodecError::BufferOverflow)?;
    into.copy_from_slice(bytes);
    *len = end;
    Ok(())
}

fn slice_reserve<'s>(
    storage: &'s mut [u8],
    len: &mut usize,
    n: usize,
) -> Result<Option<&'s mut [u8]>, CodecError> {
    let end = len.wrapping_add(n);
    let window = storage
        .get_mut(*len..end)
        .ok_or(CodecError::BufferOverflow)?;
    *len = end;
    Ok(Some(window))
}

fn slice_reserve_rest<'s>(storage: &'s mut [u8], len: &mut usize) -> Option<&'s mut [u8]> {
    let end = storage.len();
    // `len` never passes the storage's end, so the rest is a window, empty at worst.
    let window = storage.get_mut(*len..)?;
    *len = end;
    Some(window)
}

/// A [`TxBuf`] that keeps no byte and counts the ones written to it.
///
/// What a send finds a message's length with when it holds the encoder its dispatch then runs
/// into the lent slot (`encoded_len`): the count and the write are then one compiled encoder,
/// where the codec's `measure` compiles the same field walk a second time over a sink of its
/// own type. It holds nothing to send, so [`TxBuf::as_slice`] is empty and it hands out no
/// window; it is never given to a link.
#[derive(Debug, Default)]
pub struct CountTxBuf {
    len: usize,
}

impl CountTxBuf {
    /// A count of nothing.
    pub const fn new() -> Self {
        Self { len: 0 }
    }
}

impl TxBuf for CountTxBuf {
    type Error = CodecError;

    fn len(&self) -> usize {
        self.len
    }

    fn as_slice(&self) -> &[u8] {
        &[]
    }

    fn truncate(&mut self, len: usize) {
        if len < self.len {
            self.len = len;
        }
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.len = self.len.saturating_add(bytes.len());
        Ok(())
    }

    fn append_byte(&mut self, _byte: u8) -> Result<(), CodecError> {
        self.len = self.len.saturating_add(1);
        Ok(())
    }
}

/// Adapts a [`TxBuf`] to the codec's [`SceSink`].
///
/// Like `VecSink`, it reports the bytes written by THIS sink since it wrapped
/// the buffer, not the buffer's absolute length, so codec emit stays
/// positionally consistent when the destination already holds a frame prefix
/// (the batching writer appends a message to an open frame).
///
/// It holds its buffer by `B`: the handle the body encoders write ([`SinkBuf`]), or a mutable
/// borrow of a buffer of any type ([`Self::over`]).
pub struct TxSink<'a, B: TxBuf = SinkBuf<'a>> {
    buf: B,
    start: usize,
    held: core::marker::PhantomData<&'a ()>,
}

/// What the sink the body encoders write holds its buffer by: the closed handle
/// ([`EncodeBuf`]) in a build that lends outbound slots, a borrow of the heap's vector in one
/// that never does.
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
pub type SinkBuf<'a> = EncodeBuf<'a>;
/// See the lending form above.
#[cfg(all(not(feature = "transport-tx-lend"), feature = "alloc"))]
pub type SinkBuf<'a> = &'a mut alloc::vec::Vec<u8>;

/// A buffer borrowed mutably is the buffer: what lets a sink hold a borrow of a buffer of any
/// type ([`TxSink::over`]).
impl<T: TxBuf + ?Sized> TxBuf for &mut T {
    type Error = T::Error;

    fn len(&self) -> usize {
        (**self).len()
    }

    fn is_empty(&self) -> bool {
        (**self).is_empty()
    }

    fn as_slice(&self) -> &[u8] {
        (**self).as_slice()
    }

    fn truncate(&mut self, len: usize) {
        (**self).truncate(len);
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        (**self).append(bytes)
    }

    fn append_byte(&mut self, byte: u8) -> Result<(), Self::Error> {
        (**self).append_byte(byte)
    }

    fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, Self::Error> {
        (**self).reserve(n)
    }

    fn reserve_rest(&mut self) -> Option<&mut [u8]> {
        (**self).reserve_rest()
    }
}

/// The buffer every body encoder is written against, in a build that lends outbound slots
/// (`transport-tx-lend`) or has no heap: a mutable borrow of one of the buffers the build writes
/// a frame into, so one encoder serves a heap vector ([`over_vec`]) and a link's slot alike.
///
/// The set is closed: a buffer is handed over by its `From`, and a buffer of a type it does not
/// name is a compile error where it is handed over. Each write is one match over the set, so the
/// encoders call no table of function pointers, which a shared library's loader would relocate.
/// A build that never lends names the vector itself: its sink then cannot refuse a write, the
/// codec's `?` after each write folds away, and the encoders are the size they were when they
/// wrote a `VecSink`. The choice is a feature and not a generic parameter because the link a
/// session writes to is a trait object, so no type reachable from the session can prove that a
/// slot is never lent.
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
pub struct EncodeBuf<'a> {
    to: To<'a>,
}
/// See the lending form above.
#[cfg(all(not(feature = "transport-tx-lend"), feature = "alloc"))]
pub type EncodeBuf<'a> = alloc::vec::Vec<u8>;

/// The buffers an [`EncodeBuf`] is a borrow of.
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
enum To<'a> {
    /// A [`SliceTxBuf`]'s storage and length.
    Slice {
        storage: &'a mut [u8],
        len: &'a mut usize,
    },
    /// A slice buffer's storage seen through `window`, which holds the buffer's length: of what
    /// is written, only the window's range reaches the storage.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        feature = "storage-profile"
    ))]
    Window {
        storage: &'a mut [u8],
        window: &'a mut Window,
    },
    Count(&'a mut CountTxBuf),
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        wz_data_send,
        any(feature = "session-multicast", feature = "session-unicast"),
        feature = "storage-profile"
    ))]
    Digest(&'a mut crate::send_place::MessageDigest),
    /// A buffer of a test's own, to watch how the encoders write.
    #[cfg(test)]
    Probe(&'a mut (dyn TxBuf<Error = CodecError> + 'a)),
}

#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
impl<'a> EncodeBuf<'a> {
    fn of(to: To<'a>) -> Self {
        Self { to }
    }

    /// The same buffer, for a shorter borrow: what a writer handed `&mut EncodeBuf` hands on.
    // One body: each writer that hands its buffer on is a call, not a match of every buffer.
    #[inline(never)]
    pub fn again(&mut self) -> EncodeBuf<'_> {
        EncodeBuf::of(match &mut self.to {
            To::Slice { storage, len } => To::Slice { storage, len },
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            To::Window { storage, window } => To::Window { storage, window },
            To::Count(count) => To::Count(count),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => To::Digest(digest),
            #[cfg(test)]
            To::Probe(probe) => To::Probe(&mut **probe),
        })
    }

    /// Run `write` on this buffer seen through `window`: of what it writes, only the bytes from
    /// the window's start up to its end reach the buffer, which holds them after it. `None`, with
    /// nothing run, for a buffer that is not a slice's: a fragment is cut only into a slot, and
    /// never from a fragment.
    ///
    /// The window holds the buffer's length while it is written through, so a handle seen through
    /// a window is no larger than a slice's.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        feature = "storage-profile"
    ))]
    pub(crate) fn through_window<R>(
        &mut self,
        window: &mut Window,
        write: impl FnOnce(EncodeBuf<'_>) -> R,
    ) -> Option<R> {
        let To::Slice { storage, len } = &mut self.to else {
            return None;
        };
        window.kept = **len;
        let answer = write(EncodeBuf::of(To::Window {
            storage,
            window: &mut *window,
        }));
        **len = window.kept;
        Some(answer)
    }
}

// Each write is one body for every buffer of the set: a call of it at each place an encoder
// writes, where the trait object it replaces was a call through a table.
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
impl TxBuf for EncodeBuf<'_> {
    type Error = CodecError;

    #[inline(never)]
    fn len(&self) -> usize {
        match &self.to {
            To::Slice { len, .. } => **len,
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            // A window's length is the message position, which an encoder reads back.
            To::Window { window, .. } => window.pos,
            To::Count(count) => count.len(),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => digest.len(),
            #[cfg(test)]
            To::Probe(probe) => probe.len(),
        }
    }

    #[inline(never)]
    fn as_slice(&self) -> &[u8] {
        match &self.to {
            To::Slice { storage, len } => slice_written(storage, **len),
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            // A window holds nothing of its own: what it passed on is read from the slot.
            To::Window { .. } => &[],
            To::Count(count) => count.as_slice(),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => digest.as_slice(),
            #[cfg(test)]
            To::Probe(probe) => probe.as_slice(),
        }
    }

    #[inline(never)]
    fn truncate(&mut self, to: usize) {
        match &mut self.to {
            To::Slice { len, .. } => slice_truncate(len, to),
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            // A window cannot take back a byte it passed on, and is never rolled back.
            To::Window { .. } => {}
            To::Count(count) => count.truncate(to),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => digest.truncate(to),
            #[cfg(test)]
            To::Probe(probe) => probe.truncate(to),
        }
    }

    #[inline(never)]
    fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        match &mut self.to {
            To::Slice { storage, len } => slice_append(storage, len, bytes),
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            To::Window { storage, window } => window.pass(bytes, storage),
            To::Count(count) => count.append(bytes),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => digest.append(bytes),
            #[cfg(test)]
            To::Probe(probe) => probe.append(bytes),
        }
    }

    #[inline(never)]
    fn append_byte(&mut self, byte: u8) -> Result<(), CodecError> {
        self.append(core::slice::from_ref(&byte))
    }

    #[inline(never)]
    fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, CodecError> {
        match &mut self.to {
            To::Slice { storage, len } => slice_reserve(storage, len, n),
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            To::Window { .. } => Ok(None),
            To::Count(count) => count.reserve(n),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => digest.reserve(n),
            #[cfg(test)]
            To::Probe(probe) => probe.reserve(n),
        }
    }

    #[inline(never)]
    fn reserve_rest(&mut self) -> Option<&mut [u8]> {
        match &mut self.to {
            To::Slice { storage, len } => slice_reserve_rest(storage, len),
            #[cfg(all(
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                feature = "storage-profile"
            ))]
            To::Window { .. } => None,
            To::Count(count) => count.reserve_rest(),
            #[cfg(all(
                feature = "tx-kept-chain",
                feature = "transport-fragmentation",
                feature = "transport-tx-lend",
                wz_data_send,
                any(feature = "session-multicast", feature = "session-unicast"),
                feature = "storage-profile"
            ))]
            To::Digest(digest) => digest.reserve_rest(),
            #[cfg(test)]
            To::Probe(probe) => probe.reserve_rest(),
        }
    }

    // A slice hands over its storage past its length, and holds what the message took of it: the
    // room is proven once, by the one who lays the whole message, and nothing is staged or
    // copied. Every other buffer lays nothing, and the message is written to it as before.
    #[inline(always)]
    fn lay_rest(&mut self, lay: impl FnOnce(&mut [u8]) -> Option<usize>) -> bool {
        let To::Slice { storage, len } = &mut self.to else {
            return false;
        };
        let Some(room) = storage.get_mut(**len..) else {
            return false;
        };
        let room_len = room.len();
        match lay(room) {
            Some(end) if end <= room_len => {
                **len = len.saturating_add(end);
                true
            }
            _ => false,
        }
    }
}

#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
impl<'a, 'b> From<&'a mut EncodeBuf<'b>> for EncodeBuf<'a> {
    fn from(buf: &'a mut EncodeBuf<'b>) -> Self {
        buf.again()
    }
}

#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
impl<'a, 'b> From<&'a mut SliceTxBuf<'b>> for EncodeBuf<'a> {
    fn from(buf: &'a mut SliceTxBuf<'b>) -> Self {
        Self::of(To::Slice {
            storage: &mut *buf.storage,
            len: &mut buf.len,
        })
    }
}

#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
impl<'a> From<&'a mut CountTxBuf> for EncodeBuf<'a> {
    fn from(count: &'a mut CountTxBuf) -> Self {
        Self::of(To::Count(count))
    }
}

#[cfg(all(
    feature = "tx-kept-chain",
    feature = "transport-fragmentation",
    feature = "transport-tx-lend",
    wz_data_send,
    any(feature = "session-multicast", feature = "session-unicast"),
    feature = "storage-profile"
))]
impl<'a> From<&'a mut crate::send_place::MessageDigest> for EncodeBuf<'a> {
    fn from(digest: &'a mut crate::send_place::MessageDigest) -> Self {
        Self::of(To::Digest(digest))
    }
}

#[cfg(all(test, any(feature = "transport-tx-lend", not(feature = "alloc"))))]
impl<'a> From<&'a mut (dyn TxBuf<Error = CodecError> + 'a)> for EncodeBuf<'a> {
    fn from(probe: &'a mut (dyn TxBuf<Error = CodecError> + 'a)) -> Self {
        Self::of(To::Probe(probe))
    }
}

/// A test's own growable buffer: a test reads back what an encoder wrote without a slot of a
/// length it must choose, which a build's own writes never do ([`over_vec`]).
#[cfg(all(test, feature = "alloc", feature = "transport-tx-lend"))]
impl<'a> From<&'a mut alloc::vec::Vec<u8>> for EncodeBuf<'a> {
    fn from(vector: &'a mut alloc::vec::Vec<u8>) -> Self {
        Self::of(To::Probe(vector))
    }
}

/// Run `write` over `vector` as the buffer the build's encoders are written against, what it
/// writes appended to what the vector holds.
///
/// In a build that lends a slot the handle names no vector, so that no write carries a growth
/// path an image without a heap write would still link. A message that fits the room the vector
/// holds is written there once, as into a slot; one that does not is counted, the vector grown
/// by that count once, and written again into it. The passes write the same bytes, since a
/// buffer that hands out no window has the writer append what it would have stored there
/// ([`TxBuf::reserve`], [`TxBuf::reserve_rest`]); what the last answers is the answer.
#[cfg(feature = "alloc")]
pub fn over_vec<T>(
    vector: &mut alloc::vec::Vec<u8>,
    mut write: impl FnMut(&mut EncodeBuf<'_>) -> Result<T, CodecError>,
) -> Result<T, CodecError> {
    #[cfg(feature = "transport-tx-lend")]
    {
        let (at, room) = (vector.len(), vector.capacity());
        if room > at {
            if let Some(written) = fill_vec(vector, at, room, &mut write) {
                return written;
            }
        }
        let mut count = CountTxBuf { len: at };
        // The count's answer is the fill's: the same writes, refused at the same place.
        let _ = write(&mut EncodeBuf::from(&mut count));
        let end = count.len.max(at);
        fill_vec(vector, at, end, &mut write).unwrap_or(Err(CodecError::BufferOverflow))
    }
    #[cfg(not(feature = "transport-tx-lend"))]
    {
        write(vector)
    }
}

/// Write `write` into `vector` grown to `end` bytes from its length `at`, and keep what it
/// wrote: `None`, with the vector as it was, where the message did not fit.
#[cfg(all(feature = "alloc", feature = "transport-tx-lend"))]
fn fill_vec<T>(
    vector: &mut alloc::vec::Vec<u8>,
    at: usize,
    end: usize,
    write: &mut impl FnMut(&mut EncodeBuf<'_>) -> Result<T, CodecError>,
) -> Option<Result<T, CodecError>> {
    vector.resize(end, 0);
    let mut tail = SliceTxBuf {
        storage: vector.as_mut_slice(),
        len: at,
    };
    let written = write(&mut EncodeBuf::from(&mut tail));
    let kept = tail.len;
    if matches!(written, Err(CodecError::BufferOverflow)) {
        vector.truncate(at);
        return None;
    }
    vector.truncate(kept);
    Some(written)
}

/// The part of a message that reaches the buffer an [`EncodeBuf::through_window`] is made over:
/// the bytes from `start` up to `end` of what is written through it, every other byte counted and
/// dropped.
/// What lets one fragment of a message be encoded straight into its slot: the encoder runs as it
/// always does, and the slot receives exactly its fragment's range of the message, with no copy of
/// the message in between.
///
/// The buffer's length seen through it is the MESSAGE position, not the bytes kept, because that
/// is what an encoder reads back through its sink (`SceSink::position`) and the two must agree for
/// the encoder to behave as it does over a whole buffer.
#[cfg(all(
    feature = "transport-fragmentation",
    feature = "transport-tx-lend",
    feature = "storage-profile"
))]
pub(crate) struct Window {
    start: usize,
    end: usize,
    /// Message bytes written through the window so far.
    pos: usize,
    /// The length of the buffer the window is made over: what it held, then what the window
    /// kept of the message.
    kept: usize,
}

#[cfg(all(
    feature = "transport-fragmentation",
    feature = "transport-tx-lend",
    feature = "storage-profile"
))]
impl Window {
    /// The window over the bytes from `start` up to `end` of a message, nothing written yet.
    pub(crate) fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            pos: 0,
            kept: 0,
        }
    }

    /// The message length written through the window.
    pub(crate) fn reached(&self) -> usize {
        self.pos
    }

    /// Count `bytes` as written and append the window's part of them to the slice `storage`,
    /// the buffer the window is made over.
    fn pass(&mut self, bytes: &[u8], storage: &mut [u8]) -> Result<(), CodecError> {
        let from = self.pos;
        let reach = from
            .checked_add(bytes.len())
            .ok_or(CodecError::BufferOverflow)?;
        let lo = core::cmp::max(from, self.start);
        let hi = core::cmp::min(reach, self.end);
        if lo < hi {
            // `from <= lo < hi <= reach`: the window's part of `bytes`.
            let part = bytes
                .get(lo.saturating_sub(from)..hi.saturating_sub(from))
                .ok_or(CodecError::BufferOverflow)?;
            slice_append(storage, &mut self.kept, part)?;
        }
        self.pos = reach;
        Ok(())
    }
}

/// Whether this build is the LEND-ONLY profile (`tx-lend-only`, fixed-memory
/// step S4): every frame the session sends is encoded into a slot its link
/// lends, and a send for which none is lent is a counted refusal, never a frame
/// built on the heap.
///
/// A constant and not only a `cfg`, so a crate that is written for the other
/// profile can read the fact: the AP's `wz-runtime-tokio` falls back to a heap
/// frame when its pool is dry, and a session that refused there instead would
/// be a regression no test of the AP's own configuration could see. Such a
/// crate refuses the build that disagrees with [`heap_fallback_profile!`](crate::heap_fallback_profile), raised
/// before its names resolve, and not with an assertion on this constant.
pub const TX_LEND_ONLY: bool = cfg!(feature = "tx-lend-only");

/// Whether this build compiled the per-session slot profile (`session-slot`,
/// fixed-memory step S5): `false` on every build the AP links. (Here, beside
/// [`TX_LEND_ONLY`], because this module is compiled in every build and the
/// session bundle's is not.)
///
/// A crate that shares this one with an MCU build and cannot work on that
/// profile does not assert this constant: it wraps its items in
/// [`heap_session_profile!`](crate::heap_session_profile). The selector does not
/// add to the heap forms, it replaces them (the session handle, the link sink,
/// the received extension chains), so a heap crate that a build graph unified it
/// into fails to type-check, and an assertion on a constant is evaluated after
/// the type check: its message is the one such a build does not print.
pub const SESSION_SLOT: bool = cfg!(feature = "session-slot");

/// The items given, on a build of the heap session profile; on a build that
/// compiled the per-session slot profile (`session-slot`), one `compile_error!`
/// that names the crate refused and the cause, and no item.
///
/// For a crate written for the heap profile only, at its root and given no
/// items (`"crate-name";`). Features unify across the build graph, and a
/// workspace-wide `--all-features` turns this selector on from every crate that
/// has it; without the refusal such a build reports each heap item of the crate
/// that the slot profile lacks, and no line of it names the selector. The
/// refusal is raised while the crate's macros expand, before the crate's items
/// are resolved or type-checked, so it is the first error of the build. Items
/// given to it are dropped with it and add no error of their own, but a root's
/// `mod` declarations are not given: rustfmt does not read a macro's body, and
/// the modules declared in one would be formatted by no `cargo fmt`.
#[cfg(not(feature = "session-slot"))]
#[macro_export]
macro_rules! heap_session_profile {
    ($krate:literal; $($items:tt)*) => { $($items)* };
}

/// See the heap-profile form of this macro: the refusal, on a build that
/// compiled the slot profile.
#[cfg(feature = "session-slot")]
#[macro_export]
macro_rules! heap_session_profile {
    ($krate:literal; $($items:tt)*) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " is written for the heap session profile, and this build turned on \
             `wz-session-core/session-slot`, the per-session slot profile of an MCU image. \
             The two are exclusive: the slot profile replaces the heap forms of the session \
             and does not add to them. The selector reached this crate by feature \
             unification (a workspace-wide `--all-features`, or a crate of this build that \
             names it on a dependency line); build this crate and the slot image apart."
        ));
    };
}

/// Nothing, on a build whose session falls back to the heap where a lent form cannot carry a
/// frame, a record or a key; on a build that compiled one of the cooperative C library's lend-only
/// selectors (`tx-lend-only`, `rx-lent-only`, `session-keeps-keyexprs`), one `compile_error!`
/// for each, naming the crate refused and the selector.
///
/// For a crate written for that fallback (the AP's), at its root (`"crate-name"`). A selector
/// compiles out names such a crate reads (`send_deferral` under `tx-lend-only`), and an assertion
/// on [`TX_LEND_ONLY`] is evaluated only after the crate's names resolve, so a build the selector
/// reached by feature unification stopped on an unresolved import that names no selector. This
/// refusal is raised while the crate's macros expand, before its names are resolved.
#[macro_export]
macro_rules! heap_fallback_profile {
    ($krate:literal) => {
        $crate::__refuse_tx_lend_only!($krate);
        $crate::__refuse_rx_lent_only!($krate);
        $crate::__refuse_session_keeps_keyexprs!($krate);
    };
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile): nothing without `tx-lend-only`.
#[doc(hidden)]
#[cfg(not(feature = "tx-lend-only"))]
#[macro_export]
macro_rules! __refuse_tx_lend_only {
    ($krate:literal) => {};
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile), on a build with `tx-lend-only`.
#[doc(hidden)]
#[cfg(feature = "tx-lend-only")]
#[macro_export]
macro_rules! __refuse_tx_lend_only {
    ($krate:literal) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " needs the heap fallback for a send the link lends no slot for, and this build \
             turned on `wz-session-core/tx-lend-only` (the MCU lend-only profile, and the \
             cooperative C library's: wz-capi-pico's `os-host`, `os-zephyr`). The selector \
             reached this crate by feature unification; a C library names one engine."
        ));
    };
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile): nothing without `rx-lent-only`.
#[doc(hidden)]
#[cfg(not(feature = "rx-lent-only"))]
#[macro_export]
macro_rules! __refuse_rx_lent_only {
    ($krate:literal) => {};
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile), on a build with `rx-lent-only`.
#[doc(hidden)]
#[cfg(feature = "rx-lent-only")]
#[macro_export]
macro_rules! __refuse_rx_lent_only {
    ($krate:literal) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " delivers through the owned projection what the lent form cannot carry, and this \
             build turned on `wz-session-core/rx-lent-only` (the lent-only receive of the \
             cooperative C library: wz-capi-pico's `os-host`, `os-zephyr`). The selector \
             reached this crate by feature unification; a C library names one engine."
        ));
    };
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile): nothing without `session-keeps-keyexprs`.
#[doc(hidden)]
#[cfg(not(feature = "session-keeps-keyexprs"))]
#[macro_export]
macro_rules! __refuse_session_keeps_keyexprs {
    ($krate:literal) => {};
}

/// One refusal of [`heap_fallback_profile!`](crate::heap_fallback_profile), on a build with `session-keeps-keyexprs`.
#[doc(hidden)]
#[cfg(feature = "session-keeps-keyexprs")]
#[macro_export]
macro_rules! __refuse_session_keeps_keyexprs {
    ($krate:literal) => {
        ::core::compile_error!(::core::concat!(
            $krate,
            " reads the key expressions this node declared from the link it declared them \
             through, and this build turned on `wz-session-core/session-keeps-keyexprs` (the \
             cooperative C library's: wz-capi-pico's `os-host`, `os-zephyr`), which compiles \
             that table out. The selector reached this crate by feature unification; a C \
             library names one engine."
        ));
    };
}

impl<'a> TxSink<'a> {
    /// Wrap `buf`, a buffer of the build's closed set ([`SinkBuf`]); the position starts at the
    /// buffer's current length.
    pub fn new(buf: impl Into<SinkBuf<'a>>) -> Self {
        Self::holding(buf.into())
    }
}

impl<'a, B: TxBuf + ?Sized> TxSink<'a, &'a mut B> {
    /// Wrap a buffer of any type; the position starts at its current length. [`Self::new`] is
    /// this for the buffers the build's encoders are written against.
    pub fn over(buf: &'a mut B) -> Self {
        Self::holding(buf)
    }
}

impl<B: TxBuf> TxSink<'_, B> {
    fn holding(buf: B) -> Self {
        let start = buf.len();
        Self {
            buf,
            start,
            held: core::marker::PhantomData,
        }
    }

    /// The next `n` bytes of the buffer as a window to fill, or `None` when the buffer hands
    /// none out (see [`TxBuf::reserve`]). The sink's position counts the window as written.
    pub fn reserve(&mut self, n: usize) -> Result<Option<&mut [u8]>, B::Error> {
        self.buf.reserve(n)
    }

    /// All the room the buffer has left as a window to fill from its front, or `None` (see
    /// [`TxBuf::reserve_rest`]). The sink's position counts the whole window as written until
    /// [`Self::rewind_to`] gives back what was not.
    pub fn reserve_rest(&mut self) -> Option<&mut [u8]> {
        self.buf.reserve_rest()
    }

    /// Keep only what this sink wrote up to `position` (its own count, as
    /// [`SceSink::position`] reads it): the rest of a window [`Self::reserve_rest`] handed out,
    /// or all of a message refused part way. A position at or past the sink's changes nothing.
    pub fn rewind_to(&mut self, position: usize) {
        self.buf.truncate(self.start.saturating_add(position));
    }

    /// Lay a message into the room the buffer has left ([`TxBuf::lay_rest`]): whether it was.
    /// The sink's position counts what was laid.
    pub fn lay_rest(&mut self, lay: impl FnOnce(&mut [u8]) -> Option<usize>) -> bool {
        self.buf.lay_rest(lay)
    }
}

impl<B: TxBuf> SceSink for TxSink<'_, B>
where
    CodecError: From<B::Error>,
{
    /// A write the buffer refuses is the sink's error, and it is the codec's own: a codec that can
    /// refuse a value takes `CodecError: From<Self::Error>`, which this type meets by being it.
    type Error = CodecError;

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.buf.append(bytes).map_err(CodecError::from)
    }

    fn write_u8(&mut self, b: u8) -> Result<(), CodecError> {
        self.buf.append_byte(b).map_err(CodecError::from)
    }

    fn position(&self) -> usize {
        self.buf.len().saturating_sub(self.start)
    }

    /// The sink's one VLE write at this width ([`Self::write_vle_inner`]).
    fn write_vle_u32(&mut self, v: u32) -> Result<(), CodecError> {
        self.write_vle_inner(u64::from(v), 32)
    }

    /// The sink's one VLE write at this width ([`Self::write_vle_inner`]).
    fn write_vle_u16(&mut self, v: u16) -> Result<(), CodecError> {
        self.write_vle_inner(u64::from(v), 16)
    }

    /// The sink's one VLE write at this width ([`Self::write_vle_inner`]).
    fn write_vle_u64(&mut self, v: u64) -> Result<(), CodecError> {
        self.write_vle_inner(v, 64)
    }

    // The one VLE write of the sink, for every width and for the codec's write over a sink of no
    // known type, which reaches this through the trait: a value of `max_bits` or fewer runs out of
    // bits before the ninth byte at every width under 64, so the 64-bit encoding is every width's,
    // and the width is not read. The whole VLE in one append, or refused whole. Encoded by the
    // codec crate's one out-of-line loop, and not by the trait's provided writer, whose encoder
    // works the length out apart and walks it again: a second encoder in the image. Out of line,
    // so each width is a call here and each buffer type a sink is made over holds one copy.
    #[inline(never)]
    fn write_vle_inner(&mut self, value: u64, _max_bits: u32) -> Result<(), CodecError> {
        let mut out = [0u8; wz_codecs::vle::VLE_LEN];
        let len = wz_codecs::vle::encode_zint_out(&mut out, value);
        self.write_bytes(out.get(..len).unwrap_or(&out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sink writes each VLE as the codec's own slice sink writes it, at every length up to the
    /// ninth byte, which carries eight bits. Turned red by an encoding that sets the flag on the
    /// ninth byte, stops a byte short, or writes part of a VLE the buffer has no room for.
    #[test]
    fn a_sink_writes_each_vle_as_the_codec_writes_it() {
        use sce_forge_runtime::codec::SliceSink;
        let values = [
            0u64,
            0x7F,
            0x80,
            0x3FFF,
            0x4000,
            0x0FFF_FFFF,
            0x1000_0005,
            (1 << 56) - 1,
            1 << 56,
            1 << 63,
            u64::MAX,
        ];
        for v in values {
            let mut storage = [0u8; 16];
            let mut buf = SliceTxBuf::new(&mut storage);
            TxSink::over(&mut buf).write_vle_u64(v).unwrap();
            let mut reference = [0u8; 16];
            let mut codec = SliceSink::new(&mut reference);
            codec.write_vle_u64(v).unwrap();
            let len = codec.position();
            assert_eq!(buf.as_slice(), &reference[..len], "the VLE of {v:#x}");
        }
        // A buffer with no room for the whole VLE is refused it whole.
        let mut storage = [0u8; 3];
        let mut buf = SliceTxBuf::new(&mut storage);
        assert!(TxSink::over(&mut buf).write_vle_u64(0x1000_0005).is_err());
        assert!(
            buf.as_slice().is_empty(),
            "nothing of a refused VLE is written"
        );
    }

    /// Every VLE write a sink offers writes the bytes the codec's slice sink writes at the same
    /// width: each width form, the write that takes the width, and the codec's out-of-line write
    /// over a sink of no known type, at each length boundary of the width and at the ninth byte.
    /// Turned red by one of them encoding apart from the others and differing at a boundary, or
    /// by the write that takes the width writing part of a VLE the buffer has no room for.
    #[test]
    fn every_vle_write_of_a_sink_writes_the_codec_bytes_at_its_width() {
        use sce_forge_runtime::codec::SliceSink;
        let widths: [(u32, &[u64]); 3] = [
            (16, &[0, 0x7F, 0x80, 0x3FFF, 0x4000, 0xFFFF]),
            (
                32,
                &[
                    0,
                    0x7F,
                    0x80,
                    0x1F_FFFF,
                    0x20_0000,
                    0x0FFF_FFFF,
                    0x1000_0000,
                    0xFFFF_FFFF,
                ],
            ),
            (64, &[0, 0x80, (1 << 56) - 1, 1 << 56, 1 << 63, u64::MAX]),
        ];
        let mut compared = 0usize;
        for (width, values) in widths {
            for &v in values {
                let mut reference = [0u8; 16];
                let mut codec = SliceSink::new(&mut reference);
                codec.write_vle_inner(v, width).unwrap();
                let len = codec.position();
                for form in 0..3 {
                    let mut storage = [0u8; 16];
                    let mut buf = SliceTxBuf::new(&mut storage);
                    let mut sink = TxSink::over(&mut buf);
                    let written = match (form, width) {
                        (0, 16) => sink.write_vle_u16(u16::try_from(v).unwrap()),
                        (0, 32) => sink.write_vle_u32(u32::try_from(v).unwrap()),
                        (0, _) => sink.write_vle_u64(v),
                        (1, _) => sink.write_vle_inner(v, width),
                        _ => sce_forge_runtime::cold::put_vle(&mut sink, v, width),
                    };
                    written.unwrap();
                    assert_eq!(
                        buf.as_slice(),
                        &reference[..len],
                        "form {form} of {v:#x} at {width} bits"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 3 * (6 + 8 + 6));
        let mut storage = [0u8; 3];
        let mut buf = SliceTxBuf::new(&mut storage);
        assert!(TxSink::over(&mut buf)
            .write_vle_inner(0x1000_0005, 32)
            .is_err());
        assert!(
            buf.as_slice().is_empty(),
            "nothing of a refused VLE is written"
        );
    }

    /// The rest of a slice buffer is one window, up to its hold, which a sink counts as written
    /// until it gives back what it did not fill. Turned red by a `reserve_rest` that leaves the
    /// length where it was, or by a `rewind_to` that counts from the buffer's start and not the
    /// sink's.
    #[test]
    fn the_rest_of_a_slice_buffer_is_one_window_and_its_unfilled_tail_is_given_back() {
        let mut storage = [0u8; 8];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[1, 2]).unwrap();
        buf.hold_to(6);
        let mut sink = TxSink::over(&mut buf);
        let window = sink.reserve_rest().expect("a slice hands its rest out");
        assert_eq!(window.len(), 4, "the room up to the hold");
        window[0] = 3;
        assert_eq!(sink.position(), 4, "the window counts as written");
        sink.rewind_to(1);
        assert_eq!(sink.position(), 1);
        assert_eq!(
            buf.as_slice(),
            &[1, 2, 3],
            "the prefix and the one byte filled"
        );
        assert_eq!(buf.remaining(), 3);
    }

    /// A buffer with no end of its own hands no rest out, and a full one hands out an empty one.
    #[test]
    fn a_vector_hands_no_rest_out_and_a_full_slice_an_empty_one() {
        #[cfg(feature = "alloc")]
        {
            let mut vector: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
            assert!(vector.reserve_rest().is_none(), "a vector grows");
        }
        let mut storage = [0u8; 2];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[1, 2]).unwrap();
        assert_eq!(buf.reserve_rest().map(|window| window.len()), Some(0));
        assert_eq!(buf.len(), 2);
    }

    #[test]
    fn a_slice_buffer_is_a_prefix_of_what_was_written() {
        let mut storage = [0u8; 8];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[1, 2, 3]).unwrap();
        buf.append_byte(4).unwrap();
        assert_eq!(buf.as_slice(), &[1, 2, 3, 4]);
        assert_eq!(buf.len(), 4);
        assert_eq!(buf.remaining(), 4);
    }

    #[test]
    fn a_slice_buffer_refuses_a_write_past_the_end_and_keeps_its_prefix() {
        let mut storage = [0u8; 4];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[9, 9, 9]).unwrap();
        assert_eq!(buf.append(&[1, 2]), Err(CodecError::BufferOverflow));
        // The refused write wrote nothing: the length is unchanged and a write
        // that does fit still lands right after the old prefix.
        assert_eq!(buf.as_slice(), &[9, 9, 9]);
        buf.append_byte(7).unwrap();
        assert_eq!(buf.as_slice(), &[9, 9, 9, 7]);
        assert_eq!(buf.append_byte(8), Err(CodecError::BufferOverflow));
    }

    #[test]
    fn a_slice_buffer_held_to_a_budget_refuses_a_write_past_it() {
        let mut storage = [0u8; 8];
        {
            let mut buf = SliceTxBuf::new(&mut storage);
            buf.append(&[1, 2]).unwrap();
            buf.hold_to(4);
            assert_eq!((buf.capacity(), buf.remaining()), (4, 2));
            assert_eq!(buf.append(&[3, 3, 3]), Err(CodecError::BufferOverflow));
            assert!(matches!(buf.reserve(3), Err(CodecError::BufferOverflow)));
            buf.append(&[3, 4]).unwrap();
            assert_eq!(buf.append_byte(5), Err(CodecError::BufferOverflow));
            buf.hold_to(1);
            assert_eq!(buf.as_slice(), &[1, 2, 3, 4], "a hold cuts no written byte");
            buf.hold_to(64);
            assert_eq!(buf.capacity(), 4, "a hold never moves the end out again");
        }
        assert_eq!(
            &storage[4..],
            &[0u8; 4],
            "nothing was written past the budget"
        );

        let mut storage = [0u8; 3];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.hold_to(16);
        assert_eq!(
            buf.capacity(),
            3,
            "storage shorter than the budget keeps its end"
        );
    }

    #[test]
    fn truncate_rolls_back_and_never_grows() {
        let mut storage = [0u8; 8];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[1, 2, 3, 4, 5]).unwrap();
        buf.truncate(2);
        assert_eq!(buf.as_slice(), &[1, 2]);
        buf.truncate(6); // past the end: nothing happens, as Vec::truncate
        assert_eq!(buf.as_slice(), &[1, 2]);
    }

    #[test]
    fn the_sink_counts_its_own_bytes_over_an_open_prefix() {
        let mut storage = [0u8; 16];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[0xAA, 0xBB]).unwrap();
        let mut sink = TxSink::new(&mut buf);
        assert_eq!(sink.position(), 0);
        sink.write_u8(1).unwrap();
        sink.write_bytes(&[2, 3]).unwrap();
        assert_eq!(sink.position(), 3);
        assert_eq!(buf.as_slice(), &[0xAA, 0xBB, 1, 2, 3]);
    }

    /// The u32 VLE is the u64 VLE of the same value, at every width a u32 takes and at both ends
    /// of each. Turned red by a u32 form that writes other bytes than the u64 form's.
    #[test]
    fn a_u32_vle_is_written_as_the_u64_vle_of_its_value() {
        let widths = [
            0u32,
            0x7F,
            0x80,
            0x3FFF,
            0x4000,
            0x1F_FFFF,
            0x20_0000,
            0x0FFF_FFFF,
            0x1000_0000,
            u32::MAX,
        ];
        for v in widths {
            let mut narrow = [0u8; 16];
            let mut narrow_buf = SliceTxBuf::new(&mut narrow);
            TxSink::new(&mut narrow_buf).write_vle_u32(v).unwrap();
            let mut wide = [0u8; 16];
            let mut wide_buf = SliceTxBuf::new(&mut wide);
            TxSink::new(&mut wide_buf)
                .write_vle_u64(u64::from(v))
                .unwrap();
            assert_eq!(narrow_buf.as_slice(), wide_buf.as_slice(), "value {v:#x}");
        }
        let mut storage = [0u8; 16];
        let mut buf = SliceTxBuf::new(&mut storage);
        TxSink::new(&mut buf).write_vle_u32(u32::MAX).unwrap();
        assert_eq!(buf.as_slice(), &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    }

    /// A sink with the trait's own writers, over a fixed array: the bytes a VLE is held to.
    struct TraitWriter {
        bytes: [u8; 16],
        len: usize,
    }

    impl SceSink for TraitWriter {
        type Error = CodecError;

        fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
            let end = self.len + bytes.len();
            self.bytes[self.len..end].copy_from_slice(bytes);
            self.len = end;
            Ok(())
        }

        fn write_u8(&mut self, b: u8) -> Result<(), CodecError> {
            self.bytes[self.len] = b;
            self.len += 1;
            Ok(())
        }

        fn position(&self) -> usize {
            self.len
        }
    }

    /// A slice buffer that counts the calls that write it.
    struct Appends<'a> {
        buf: SliceTxBuf<'a>,
        calls: usize,
    }

    impl TxBuf for Appends<'_> {
        type Error = CodecError;

        fn len(&self) -> usize {
            self.buf.len()
        }

        fn as_slice(&self) -> &[u8] {
            self.buf.as_slice()
        }

        fn truncate(&mut self, len: usize) {
            self.buf.truncate(len);
        }

        fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
            self.calls += 1;
            self.buf.append(bytes)
        }

        fn append_byte(&mut self, byte: u8) -> Result<(), CodecError> {
            self.calls += 1;
            self.buf.append_byte(byte)
        }
    }

    /// The sink writes a VLE of each width in the bytes of the codec's own writer, at both ends of
    /// every width the form takes, and in one call of its buffer. Turned red by an encoding that
    /// differs from the trait's writer in a byte, and by a writer that appends a byte at a time.
    #[test]
    fn a_vle_is_the_codecs_bytes_in_one_append() {
        let mut edges = std::vec![0u64, 1, u64::MAX];
        for bits in (7..64).step_by(7) {
            edges.push((1u64 << bits) - 1);
            edges.push(1u64 << bits);
        }
        for value in edges {
            for width in [16u32, 32, 64] {
                if width < 64 && value >> width != 0 {
                    continue;
                }
                let mut want = TraitWriter {
                    bytes: [0; 16],
                    len: 0,
                };
                let mut storage = [0u8; 16];
                let mut got = Appends {
                    buf: SliceTxBuf::new(&mut storage),
                    calls: 0,
                };
                let mut sink = TxSink::over(&mut got);
                match width {
                    16 => {
                        want.write_vle_u16(value as u16).unwrap();
                        sink.write_vle_u16(value as u16).unwrap();
                    }
                    32 => {
                        want.write_vle_u32(value as u32).unwrap();
                        sink.write_vle_u32(value as u32).unwrap();
                    }
                    _ => {
                        want.write_vle_u64(value).unwrap();
                        sink.write_vle_u64(value).unwrap();
                    }
                }
                assert_eq!(
                    got.as_slice(),
                    &want.bytes[..want.len],
                    "the u{width} VLE of {value:#x}"
                );
                assert_eq!(got.calls, 1, "the u{width} VLE of {value:#x}");
            }
        }
    }

    /// A VLE past the room is refused whole: the buffer keeps the length it had. Turned red by a
    /// writer that appends what fits before it refuses.
    #[test]
    fn a_vle_past_the_room_is_refused_whole() {
        let mut storage = [0u8; 3];
        let mut buf = SliceTxBuf::new(&mut storage);
        buf.append(&[9]).unwrap();
        assert_eq!(
            TxSink::over(&mut buf).write_vle_u64(0x4000),
            Err(CodecError::BufferOverflow)
        );
        assert_eq!(buf.as_slice(), &[9]);
    }

    #[test]
    fn the_sink_surfaces_the_buffers_refusal() {
        let mut storage = [0u8; 2];
        let mut buf = SliceTxBuf::new(&mut storage);
        let mut sink = TxSink::new(&mut buf);
        sink.write_u8(1).unwrap();
        assert_eq!(sink.write_bytes(&[2, 3]), Err(CodecError::BufferOverflow));
    }

    #[test]
    fn a_count_buffer_counts_what_is_written_and_holds_none_of_it() {
        let mut count = CountTxBuf::new();
        {
            let mut sink = TxSink::over(&mut count);
            sink.write_u8(1).unwrap();
            sink.write_bytes(&[2, 3, 4]).unwrap();
            sink.write_bytes(&[]).unwrap();
            assert_eq!(sink.position(), 4);
            assert!(
                matches!(sink.reserve(2), Ok(None)),
                "a count hands out no window"
            );
        }
        assert_eq!(count.len(), 4);
        assert!(count.as_slice().is_empty());
        count.truncate(9);
        assert_eq!(count.len(), 4, "a truncate past the end changes nothing");
        count.truncate(1);
        assert_eq!(count.len(), 1);
    }

    #[cfg(not(feature = "session-slot"))]
    crate::heap_session_profile! {
        "wz-session-core";
        fn given_to_the_heap_profile() -> u8 {
            7
        }
    }

    // The slot arm is a `compile_error!` and has no test that can compile; the
    // build it refuses is the check (`wz-capi-coop` with the selector unified).
    #[cfg(not(feature = "session-slot"))]
    #[test]
    fn the_heap_profile_compiles_the_items_it_is_given() {
        assert_eq!(given_to_the_heap_profile(), 7);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn a_vec_buffer_grows_and_truncates_like_the_vec_it_is() {
        let mut v: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
        let buf: &mut dyn TxBuf<Error = CodecError> = &mut v;
        buf.append(&[1, 2, 3]).unwrap();
        buf.append_byte(4).unwrap();
        assert_eq!(buf.as_slice(), &[1, 2, 3, 4]);
        buf.truncate(1);
        assert_eq!(buf.len(), 1);
        assert!(!buf.is_empty());
    }

    /// The handle over a slot writes into the slot's storage and moves the slot's length, and a
    /// write past the end is refused whole. Turned red by a handle that writes a copy of the slot,
    /// or keeps part of a write that does not fit.
    #[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
    #[test]
    fn handle_over_a_slot_writes_the_slot() {
        let mut storage = [0u8; 4];
        let mut slot = SliceTxBuf::new(&mut storage);
        {
            let mut buf = EncodeBuf::from(&mut slot);
            buf.append(&[1, 2]).unwrap();
            buf.append_byte(3).unwrap();
            assert_eq!(buf.len(), 3);
            assert_eq!(buf.as_slice(), &[1, 2, 3]);
            assert_eq!(buf.append(&[4, 5]), Err(CodecError::BufferOverflow));
            assert_eq!(buf.len(), 3, "a refused write keeps nothing");
            buf.truncate(1);
            let room = buf.reserve(2).unwrap().expect("a slot hands out a window");
            room.copy_from_slice(&[7, 8]);
            assert!(buf.reserve(2).is_err(), "past the end");
        }
        assert_eq!(slot.as_slice(), &[1, 7, 8]);
        let mut storage = [0u8; 3];
        let mut slot = SliceTxBuf::new(&mut storage);
        {
            let mut buf = EncodeBuf::from(&mut slot);
            buf.append_byte(9).unwrap();
            let rest = buf.reserve_rest().expect("the rest of a slot");
            assert_eq!(rest.len(), 2);
        }
        assert_eq!(slot.len(), 3);
    }

    /// A message laid in a slot's rest is kept where it was laid, past what the slot holds, as far
    /// as its layer says it ends; a layer that refuses, or answers an end past the room, keeps
    /// nothing; a count lays nothing and does not call the layer. Turned red by a lay that writes
    /// in front of the slot's end, keeps more or less than the layer's end, or keeps a refused one.
    #[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
    #[test]
    fn a_lay_in_the_rest_keeps_what_the_message_took() {
        let mut storage = [0u8; 8];
        let mut slot = SliceTxBuf::new(&mut storage[..6]);
        {
            let mut buf = EncodeBuf::from(&mut slot);
            buf.append_byte(1).unwrap();
            let laid = buf.lay_rest(|room| {
                assert_eq!(room.len(), 5, "the room is what the slot has left");
                room[..3].copy_from_slice(&[7, 8, 9]);
                Some(3)
            });
            assert!(laid);
            assert_eq!(buf.as_slice(), &[1, 7, 8, 9]);
            assert!(!buf.lay_rest(|room| {
                room[0] = 5;
                None
            }));
            assert!(!buf.lay_rest(|room| Some(room.len() + 1)));
            assert_eq!(
                buf.as_slice(),
                &[1, 7, 8, 9],
                "nothing of a refused lay is kept"
            );
        }
        let mut count = CountTxBuf::new();
        assert!(!EncodeBuf::from(&mut count).lay_rest(|_| panic!("a count hands out no room")));
        assert_eq!(count.len(), 0);
    }

    /// A handle handed on writes the buffer it was made over, and the count is a buffer of the
    /// set as the slot is. Turned red by a handle handed on that writes elsewhere.
    #[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
    #[test]
    fn handle_handed_on_writes_the_same_buffer() {
        let mut count = CountTxBuf::default();
        {
            let mut buf = EncodeBuf::from(&mut count);
            buf.append(&[1, 2]).unwrap();
            {
                let mut again = EncodeBuf::from(&mut buf);
                again.append_byte(3).unwrap();
                assert_eq!(again.len(), 3);
            }
            TxSink::new(&mut buf).write_bytes(&[4]).unwrap();
            assert_eq!(buf.len(), 4);
            assert!(buf.as_slice().is_empty(), "a count keeps no byte");
            assert!(matches!(buf.reserve(1), Ok(None)));
        }
        assert_eq!(count.len(), 4);
    }

    /// A vector reached through `over_vec` is written as the vector is, in a build that lends a
    /// slot and in one that does not. Turned red by `over_vec` that writes a vector of its own.
    #[cfg(feature = "alloc")]
    #[test]
    fn handle_over_a_vector_writes_the_vector() {
        let mut vector = alloc::vec![1u8];
        let len = over_vec(&mut vector, |buf| {
            TxBuf::append(buf, &[2, 3])?;
            Ok(TxBuf::len(buf))
        });
        assert_eq!(len, Ok(3));
        assert_eq!(vector, [1, 2, 3]);
    }

    /// A message that fits the room a vector reached through `over_vec` holds is written there
    /// once; one past it is counted and written again, where a build lends a slot. Turned red by
    /// `over_vec` that counts a message the vector's room holds, or keeps a byte of a write the
    /// room refused.
    #[cfg(feature = "alloc")]
    #[test]
    fn handle_over_a_vector_writes_once_where_its_room_holds_the_message() {
        let mut vector = alloc::vec::Vec::with_capacity(8);
        vector.push(1u8);
        let mut writes = 0;
        over_vec(&mut vector, |buf| {
            writes += 1;
            TxBuf::append(buf, &[2, 3])
        })
        .expect("written");
        assert_eq!(vector, [1, 2, 3]);
        assert_eq!(writes, 1, "the room held it");

        let past = alloc::vec![9u8; vector.capacity()];
        let mut writes = 0;
        over_vec(&mut vector, |buf| {
            writes += 1;
            TxBuf::append(buf, &past)
        })
        .expect("written");
        assert_eq!(vector.get(..3), Some(&[1, 2, 3][..]));
        assert_eq!(
            vector.get(3..),
            Some(past.as_slice()),
            "nothing of the refused try kept"
        );
        let passes = if cfg!(feature = "transport-tx-lend") {
            3
        } else {
            1
        };
        assert_eq!(writes, passes, "tried in the room, then counted and filled");
    }

    /// A writer that takes the rest of a buffer where it hands the rest out, and appends where it
    /// does not, leaves a vector reached through `over_vec` holding exactly what it wrote after
    /// what the vector held, its answer the one of the write that reached the vector; one that
    /// fails leaves what it wrote before failing. Turned red by `over_vec` that keeps room the
    /// write gave back, answers the count's pass, or grows the vector by other than the count.
    #[cfg(feature = "alloc")]
    #[test]
    fn handle_over_a_vector_keeps_exactly_what_was_written() {
        fn write_two(buf: &mut EncodeBuf<'_>) -> Result<&'static str, CodecError> {
            let at = TxBuf::len(buf);
            if let Some(rest) = TxBuf::reserve_rest(buf) {
                rest.get_mut(..2)
                    .ok_or(CodecError::BufferOverflow)?
                    .copy_from_slice(&[7, 8]);
                TxBuf::truncate(buf, at + 2);
                return Ok("filled");
            }
            TxBuf::append(buf, &[7, 8])?;
            Ok("appended")
        }
        let mut vector = alloc::vec![1u8];
        let answer = over_vec(&mut vector, write_two);
        assert_eq!(vector, [1, 7, 8]);
        assert_eq!(
            answer,
            Ok(if cfg!(feature = "transport-tx-lend") {
                "filled"
            } else {
                "appended"
            }),
            "the answer of the write that reached the vector"
        );

        let mut vector = alloc::vec![1u8];
        let refused = over_vec(&mut vector, |buf| {
            TxBuf::append(buf, &[2])?;
            Err::<(), _>(CodecError::CapacityExceeded)
        });
        assert_eq!(refused, Err(CodecError::CapacityExceeded));
        assert_eq!(vector, [1, 2], "what was written before the refusal");
    }

    /// A window passes on only its range of what is written through it, reports the message
    /// position, holds and hands out nothing, leaves its slot holding what it kept, and is refused
    /// over a window and over a count. Turned red by a window that passes on a byte outside its
    /// range, reports the bytes kept, leaves its slot's length where it was, nests, or is made
    /// over a buffer that is not a slot's.
    #[cfg(all(
        feature = "transport-fragmentation",
        feature = "transport-tx-lend",
        feature = "storage-profile"
    ))]
    #[test]
    fn handle_through_a_window_keeps_its_range() {
        let mut storage = [0u8; 8];
        let mut slot = SliceTxBuf::new(&mut storage);
        slot.append(&[0xAA]).unwrap();
        let mut window = Window::new(2, 5);
        EncodeBuf::from(&mut slot)
            .through_window(&mut window, |mut windowed| {
                windowed.append(&[1, 2, 3]).unwrap();
                windowed.append_byte(4).unwrap();
                windowed.append(&[5, 6]).unwrap();
                assert_eq!(windowed.len(), 6, "the message position");
                assert!(windowed.as_slice().is_empty());
                windowed.truncate(0);
                assert_eq!(windowed.len(), 6, "a window is never rolled back");
                assert!(matches!(windowed.reserve(1), Ok(None)));
                assert!(windowed.reserve_rest().is_none());
                let mut inner = Window::new(0, 1);
                assert!(
                    windowed.through_window(&mut inner, |_| ()).is_none(),
                    "no window of a window"
                );
            })
            .expect("a slot takes a window");
        assert_eq!(window.reached(), 6);
        assert_eq!(slot.as_slice(), &[0xAA, 3, 4, 5]);
        // A part that does not fit the buffer is refused.
        let mut storage = [0u8; 1];
        let mut slot = SliceTxBuf::new(&mut storage);
        let mut window = Window::new(0, 4);
        let appended = EncodeBuf::from(&mut slot)
            .through_window(&mut window, |mut windowed| windowed.append(&[1, 2]));
        assert_eq!(appended, Some(Err(CodecError::BufferOverflow)));
        assert!(
            slot.as_slice().is_empty(),
            "nothing of a refused part is kept"
        );
        // A count is no slot: a fragment is not cut from it.
        let mut count = CountTxBuf::new();
        let mut window = Window::new(0, 4);
        assert!(EncodeBuf::from(&mut count)
            .through_window(&mut window, |_| ())
            .is_none());
    }
}
