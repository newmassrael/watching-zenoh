// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Text the build lays out inline at a capacity it states, whose length lies ahead of its bytes and
//! whose room every append reads as a value ([`PlacedText`]).
//!
//! `heapless::String<N>` (0.8) lays its bytes out ahead of its length, so every read of the length
//! is an offset of `N` and every append compares with `N`: the code of a text is code of its
//! capacity, and an MCU image's text of 64 bytes reads its length with another instruction than a
//! host's of 256 (R4800: a capacity is data, not code). Here the length is the first field, at
//! the same offset for every `N`, and an append reads the room through [`super::room`], so a text
//! is one body whatever its capacity; only its memory grows with `N`.

use core::fmt;
use core::mem::MaybeUninit;
use core::ops::Deref;

use super::{room, CapacityFull, TextBacking, ZeroEmpty};

/// At most `N` bytes held in place, the length first (see the module). An append is all or
/// nothing: bytes it would carry past `N` are refused and the bytes left as they were.
// `repr(C)`: the length lies first, at the same offset for every `N`.
#[repr(C)]
pub struct PlacedBytes<const N: usize> {
    /// The bytes held: the first of the storage.
    len: usize,
    bytes: [MaybeUninit<u8>; N],
}

// SAFETY: the zero bytes of a `PlacedBytes` are a length of none and bytes nothing reads.
unsafe impl<const N: usize> ZeroEmpty for PlacedBytes<N> {}

impl<const N: usize> PlacedBytes<N> {
    /// The bytes the storage holds, read off its type: what a bound derived from the storage
    /// reads.
    pub const BYTES: usize = N;

    /// No bytes, nothing of the storage written. `const`, so one can sit in a `static`.
    pub const fn new() -> Self {
        Self {
            len: 0,
            bytes: [const { MaybeUninit::uninit() }; N],
        }
    }

    /// [`Self::new`] made at `place`, nothing written to its storage.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it.
    pub unsafe fn init_at(place: core::ptr::NonNull<Self>) {
        // SAFETY: the caller's; the storage is `MaybeUninit`, so the length alone makes it whole.
        unsafe { core::ptr::addr_of_mut!((*place.as_ptr()).len).write(0) };
    }

    /// The bytes held.
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: the first `len` bytes were written by `push_bytes`; `len` is at most the
        // room, `N`.
        unsafe { core::slice::from_raw_parts(self.bytes.as_ptr().cast::<u8>(), self.len) }
    }

    /// Append `add`, or refuse it, leaving the bytes as they were, when it would carry them past
    /// the room.
    pub fn push(&mut self, add: &[u8]) -> Result<(), CapacityFull<()>> {
        push_bytes(
            &mut self.len,
            self.bytes.as_mut_ptr().cast::<u8>(),
            room::<N>(),
            add,
        )
        .map_err(|()| CapacityFull(()))
    }

    /// Remove every byte.
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl<const N: usize> Default for PlacedBytes<N> {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Clone for PlacedBytes<N> {
    /// A copy of the bytes held, and of nothing past them.
    fn clone(&self) -> Self {
        let mut copy = Self::new();
        // The copy has the room of the bytes it copies, so what they hold fits.
        let _ = copy.push(self.as_bytes());
        copy
    }
}

impl<const N: usize> fmt::Debug for PlacedBytes<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_bytes(), f)
    }
}

/// At most `N` bytes of UTF-8 text held in place, the length first: [`PlacedBytes`] that hold a
/// whole `str`, appended only whole `str`s.
#[repr(transparent)]
pub struct PlacedText<const N: usize> {
    bytes: PlacedBytes<N>,
}

// SAFETY: the zero bytes of a `PlacedText` are its bytes' zero bytes, the empty text.
unsafe impl<const N: usize> ZeroEmpty for PlacedText<N> {}

impl<const N: usize> PlacedText<N> {
    /// The empty text, nothing of its bytes written. `const`, so one can sit in a `static`.
    pub const fn new() -> Self {
        Self {
            bytes: PlacedBytes::new(),
        }
    }

    /// [`Self::new`] made at `place`, nothing written to its bytes.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it.
    pub unsafe fn init_at(place: core::ptr::NonNull<Self>) {
        // SAFETY: the caller's; a `PlacedText` is its bytes (`repr(transparent)`).
        unsafe { PlacedBytes::init_at(place.cast::<PlacedBytes<N>>()) };
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        // SAFETY: the bytes were appended only as whole `str`s (`Self::push_str`), all or
        // nothing, and never cut, so they are a `str`.
        unsafe { core::str::from_utf8_unchecked(self.bytes.as_bytes()) }
    }

    /// Append `s`, or refuse it, leaving the text as it was, when it would carry the text past its
    /// room.
    pub fn push_str(&mut self, s: &str) -> Result<(), CapacityFull<()>> {
        self.bytes.push(s.as_bytes())
    }

    /// Append `s` as [`Self::push_str`] does, counting its bytes into `asked` whether they fit or
    /// not. `asked` starts at the text's length; once it is past the room nothing more is appended,
    /// so the text stays a prefix of everything asked for and `asked` the length the whole needs.
    /// A shell over one body for every capacity.
    #[inline(always)]
    pub(crate) fn push_counted(
        &mut self,
        asked: &mut usize,
        s: &str,
    ) -> Result<(), CapacityFull<()>> {
        push_counted(
            asked,
            s.as_bytes(),
            &mut self.bytes.len,
            self.bytes.bytes.as_mut_ptr().cast::<u8>(),
            room::<N>(),
        )
        .map_err(|()| CapacityFull(()))
    }

    /// Append one `char`, or refuse it as [`Self::push_str`] does.
    pub fn push(&mut self, c: char) -> Result<(), CapacityFull<char>> {
        let mut utf8 = [0u8; 4];
        self.push_str(c.encode_utf8(&mut utf8))
            .map_err(|_| CapacityFull(c))
    }

    /// Remove every byte.
    pub fn clear(&mut self) {
        self.bytes.clear();
    }
}

/// Append `add` to the `*len` bytes at `bytes`, a storage of `room` bytes, with one copy, all
/// or nothing: refused, `Err` with nothing written. One body for every capacity, the room a value.
/// `bytes` is the storage of a `PlacedBytes` of `room` bytes, of which the first `*len` are held.
// Out of line: every append of every text and byte buffer of every capacity calls this one body,
// and a caller keeps only the call (the inline copies gate, R4800).
#[inline(never)]
fn push_bytes(len: &mut usize, bytes: *mut u8, room: usize, add: &[u8]) -> Result<(), ()> {
    let at = *len;
    match at.checked_add(add.len()) {
        Some(end) if end <= room => {
            // SAFETY: `bytes` is a storage of `room` bytes (its callers'), so `at..end` lies in
            // it; `add` is a shared borrow, which the storage, borrowed mutably, does not overlap.
            unsafe { core::ptr::copy_nonoverlapping(add.as_ptr(), bytes.add(at), add.len()) };
            *len = end;
            Ok(())
        }
        _ => Err(()),
    }
}

/// `add` counted into `*asked` and appended to the `*len` bytes at `bytes`, a storage of `room`
/// bytes, when the count stays within the room; refused, `Err` with nothing written, when it does
/// not, and every append after it refused as well, since the count only grows. `bytes` is the
/// storage of a `PlacedBytes` of `room` bytes, of which the first `*len` are held.
// Out of line and generic over nothing: the counted append of every capacity is this one body, and
// each capacity's caller keeps a shell that hands it the room.
#[inline(never)]
fn push_counted(
    asked: &mut usize,
    add: &[u8],
    len: &mut usize,
    bytes: *mut u8,
    room: usize,
) -> Result<(), ()> {
    let wanted = asked.saturating_add(add.len());
    *asked = wanted;
    if wanted > room {
        return Err(());
    }
    push_bytes(len, bytes, room, add)
}

/// A text held whole, or refused, when it is longer than the room, as [`PlacedText::push_str`]
/// refuses it.
impl<const N: usize> TryFrom<&str> for PlacedText<N> {
    type Error = CapacityFull<()>;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        let mut held = Self::new();
        held.push_str(text)?;
        Ok(held)
    }
}

impl<const N: usize> Default for PlacedText<N> {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Clone for PlacedText<N> {
    /// A copy of the bytes held, and of nothing past them.
    fn clone(&self) -> Self {
        let mut copy = Self::new();
        // The copy has the room of the text it copies, so what the text holds fits.
        let _ = copy.push_str(self.as_str());
        copy
    }
}

impl<const N: usize> Deref for PlacedText<N> {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl<const N: usize> AsRef<str> for PlacedText<N> {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl<const N: usize> PartialEq for PlacedText<N> {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl<const N: usize> Eq for PlacedText<N> {}

impl<const N: usize> PartialEq<str> for PlacedText<N> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl<const N: usize> PartialEq<&str> for PlacedText<N> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl<const N: usize> fmt::Debug for PlacedText<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl<const N: usize> fmt::Display for PlacedText<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<const N: usize> fmt::Write for PlacedText<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s).map_err(|_| fmt::Error)
    }
}

impl<const N: usize> TextBacking for PlacedText<N> {
    #[inline(always)]
    fn empty() -> Self {
        Self::new()
    }

    fn as_str(&self) -> &str {
        Self::as_str(self)
    }

    fn push_str(&mut self, s: &str) -> Result<(), CapacityFull<()>> {
        Self::push_str(self, s)
    }

    fn push(&mut self, c: char) -> Result<(), CapacityFull<char>> {
        Self::push(self, c)
    }

    fn clear(&mut self) {
        Self::clear(self);
    }
}

#[cfg(test)]
mod tests {
    use super::PlacedText;

    /// A text made from a `str` holds it whole when it fits the room, and is refused when it is
    /// longer. Turned red by a text cut to the room or a bound read one byte off.
    #[test]
    fn a_text_made_from_a_str_is_whole_or_refused() {
        assert!(PlacedText::<4>::try_from("abcd").is_ok_and(|text| text == "abcd"));
        assert!(PlacedText::<4>::try_from("abcde").is_err());
        assert!(PlacedText::<4>::try_from("").is_ok_and(|text| text.is_empty()));
    }

    /// An append past the room is refused whole and leaves the text as it was; one that fills it
    /// exactly is taken.
    #[test]
    fn an_append_past_the_room_is_refused_whole() {
        let mut text = PlacedText::<4>::new();
        assert!(text.push_str("ab").is_ok());
        assert!(
            text.push_str("cde").is_err(),
            "five bytes in a room of four"
        );
        assert_eq!(text.as_str(), "ab", "the refused append wrote nothing");
        assert!(text.push_str("cd").is_ok(), "exactly the room");
        assert_eq!(text.as_str(), "abcd");
        assert!(text.push('x').is_err());
        text.clear();
        assert_eq!(text.as_str(), "");
    }

    /// CONTROL: the length lies first, so a text's layout puts its bytes at the same offset for
    /// every capacity; a text laid out bytes first would put them at zero.
    #[test]
    fn the_length_lies_ahead_of_the_bytes_at_every_capacity() {
        use super::PlacedBytes;
        assert_eq!(
            core::mem::offset_of!(PlacedBytes<1>, bytes),
            core::mem::size_of::<usize>()
        );
        assert_eq!(
            core::mem::offset_of!(PlacedBytes<256>, bytes),
            core::mem::size_of::<usize>()
        );
        assert_eq!(core::mem::offset_of!(PlacedBytes<256>, len), 0);
    }

    /// A counted append counts every byte asked for, and once the count is past the room it
    /// appends nothing, not even a piece that would fit, so the text stays a prefix of what was
    /// asked. The same at two capacities. Turned red by a count of the bytes held only, or by an
    /// append after a refusal.
    #[test]
    fn a_counted_append_counts_past_the_room_and_appends_nothing_after_a_refusal() {
        let mut four = PlacedText::<4>::new();
        let mut asked = 0usize;
        assert!(four.push_counted(&mut asked, "ab").is_ok());
        assert_eq!((four.as_str(), asked), ("ab", 2));
        assert!(four.push_counted(&mut asked, "cde").is_err());
        assert_eq!((four.as_str(), asked), ("ab", 5), "refused, counted");
        assert!(
            four.push_counted(&mut asked, "c").is_err(),
            "fits, but after a refusal"
        );
        assert_eq!((four.as_str(), asked), ("ab", 6));

        let mut eight = PlacedText::<8>::new();
        let mut asked = 0usize;
        for piece in ["abcd", "efgh"] {
            assert!(eight.push_counted(&mut asked, piece).is_ok());
        }
        assert_eq!((eight.as_str(), asked), ("abcdefgh", 8), "exactly the room");
        assert!(
            eight.push_counted(&mut asked, "").is_ok(),
            "nothing more at the room"
        );
        assert!(eight.push_counted(&mut asked, "i").is_err());
        assert_eq!((eight.as_str(), asked), ("abcdefgh", 9));

        // The count saturates and stays a refusal.
        let mut asked = usize::MAX - 1;
        assert!(eight.push_counted(&mut asked, "xy").is_err());
        assert_eq!(asked, usize::MAX);
    }

    /// A clone holds the text and a char is appended whole, as UTF-8.
    #[test]
    fn a_clone_and_a_char_hold_the_text() {
        let mut text = PlacedText::<8>::new();
        assert!(text.push('é').is_ok());
        assert_eq!(text.clone().as_str(), "é");
    }
}
