// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A byte string read where it lies, in one slice or in several its holder walks: what a reply's
//! payload, its attachment and its encoding's schema are as a responder hands them on
//! ([`crate::query_sink::AnswerParts`]) and as a get of this session is handed them
//! ([`crate::reply_sink::ReplyRef`]). A sample kept as a chain of fixed chunks is answered out of
//! its chunks, so nothing is copied together on its way to the wire or to a local get.
//!
//! The walked form is built only with `advanced-cache`, the one capability that lends a run in
//! several slices: without it a run is one slice, and every reader of it is a reader of a slice.
//! Its readers are offered for inlining only then: where a run may be walked, an inlined reader
//! carries the walked arm into every caller of it.

/// A byte string its holder hands slice by slice, in order: the walk of a chain of chunks. Its
/// `len` is the bytes `each` hands, the same each time it is asked; `each` hands each slice once.
#[cfg(feature = "advanced-cache")]
pub trait RunWalk: Sync {
    /// The bytes of every slice together.
    fn len(&self) -> usize;

    /// Whether the run holds no byte.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hand each slice to `f`, in order, each once.
    fn each(&self, f: &mut dyn FnMut(&[u8]));
}

/// A byte string lent for `'a`: one slice, or a run its holder walks.
#[derive(Clone, Copy)]
pub enum RunRef<'a> {
    /// The bytes, in one slice.
    Flat(&'a [u8]),
    /// The bytes as their holder walks them.
    #[cfg(feature = "advanced-cache")]
    Walked(&'a dyn RunWalk),
}

impl<'a> RunRef<'a> {
    /// The run of no byte.
    pub const EMPTY: Self = Self::Flat(&[]);

    /// The bytes of the run.
    // Out of line where a run may be walked: every reader asks a run its length, most of them for
    // several runs. A slice's length where it is not.
    #[cfg_attr(feature = "advanced-cache", inline(never))]
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub fn len(&self) -> usize {
        match self {
            Self::Flat(bytes) => bytes.len(),
            #[cfg(feature = "advanced-cache")]
            Self::Walked(walk) => walk.len(),
        }
    }

    /// Whether the run holds no byte.
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hand each slice of the run to `f`, in order.
    // Out of line where a run may be walked: a reader of a run, one slice or walked, that walks it
    // through a callback of its own walks it through this one body.
    #[cfg_attr(feature = "advanced-cache", inline(never))]
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub fn each(&self, f: &mut dyn FnMut(&[u8])) {
        self.slices(f);
    }

    /// Hand each slice of the run to `f`, in order: a call of `f` itself for a run of one slice,
    /// so a reader of one slice reads it with no call through a callback.
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn slices(&self, mut f: impl FnMut(&[u8])) {
        match self {
            Self::Flat(bytes) => f(bytes),
            #[cfg(feature = "advanced-cache")]
            Self::Walked(walk) => walk.each(&mut f),
        }
    }

    /// The bytes, when they lie in one slice the run lends for `'a`; `None` for a walked run,
    /// which a reader takes slice by slice ([`Self::each`]).
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub const fn flat(&self) -> Option<&'a [u8]> {
        match self {
            Self::Flat(bytes) => Some(bytes),
            #[cfg(feature = "advanced-cache")]
            Self::Walked(_) => None,
        }
    }

    /// The run's first bytes copied into the start of `out`, as many as `out` holds, and how
    /// many: the run's length when `out` holds it whole. The one copy every reader that keeps a
    /// run where it has room for it makes, whichever form the run lies in.
    // Out of line where a run may be walked: as `each`.
    #[cfg_attr(feature = "advanced-cache", inline(never))]
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    pub fn copy_into(&self, out: &mut [u8]) -> usize {
        let mut rest = out;
        let mut copied = 0usize;
        self.slices(|slice| {
            let take = slice.len().min(rest.len());
            let (to, after) = core::mem::take(&mut rest).split_at_mut(take);
            if let Some(from) = slice.get(..take) {
                to.copy_from_slice(from);
            }
            rest = after;
            copied = copied.saturating_add(take);
        });
        copied
    }

    /// The bytes, copied into a vector of their own.
    #[cfg(feature = "alloc")]
    pub fn to_vec(&self) -> alloc::vec::Vec<u8> {
        let mut bytes = alloc::vec::Vec::with_capacity(self.len());
        self.slices(|slice| bytes.extend_from_slice(slice));
        bytes
    }

    /// The bytes in one slice: borrowed where the run lends one, copied together when it is
    /// walked, for a reader that takes a byte string only whole.
    #[cfg(feature = "alloc")]
    pub fn as_cow(&self) -> alloc::borrow::Cow<'a, [u8]> {
        match self.flat() {
            Some(bytes) => alloc::borrow::Cow::Borrowed(bytes),
            None => alloc::borrow::Cow::Owned(self.to_vec()),
        }
    }

    /// Whether the bytes from `at` are `bytes`, wherever the run's slices break.
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn holds_at(&self, at: usize, bytes: &[u8]) -> bool {
        let mut start = 0usize;
        let mut same = true;
        self.slices(|slice| {
            let end = start.saturating_add(slice.len());
            let (from, to) = (at.max(start), at.saturating_add(bytes.len()).min(end));
            if from < to {
                // `from` lies at or past both `start` and `at`, and `to` past `from`.
                let in_slice = from.wrapping_sub(start)..to.wrapping_sub(start);
                let in_bytes = from.wrapping_sub(at)..to.wrapping_sub(at);
                same &= slice.get(in_slice) == bytes.get(in_bytes);
            }
            start = end;
        });
        same
    }
}

impl<'a> From<&'a [u8]> for RunRef<'a> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn from(bytes: &'a [u8]) -> Self {
        Self::Flat(bytes)
    }
}

impl<'a, const N: usize> From<&'a [u8; N]> for RunRef<'a> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn from(bytes: &'a [u8; N]) -> Self {
        Self::Flat(bytes)
    }
}

/// Two runs are equal where their bytes are, whatever their forms.
impl PartialEq for RunRef<'_> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        let mut at = 0usize;
        let mut same = true;
        self.slices(|slice| {
            same = same && other.holds_at(at, slice);
            at = at.saturating_add(slice.len());
        });
        same
    }
}

impl Eq for RunRef<'_> {}

impl PartialEq<[u8]> for RunRef<'_> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &[u8]) -> bool {
        self.len() == other.len() && self.holds_at(0, other)
    }
}

impl PartialEq<&[u8]> for RunRef<'_> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &&[u8]) -> bool {
        *self == **other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for RunRef<'_> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &[u8; N]) -> bool {
        *self == other[..]
    }
}

impl<const N: usize> PartialEq<&[u8; N]> for RunRef<'_> {
    #[cfg_attr(not(feature = "advanced-cache"), inline)]
    fn eq(&self, other: &&[u8; N]) -> bool {
        *self == other[..]
    }
}

/// The bytes, as a slice of them prints, in either form.
impl core::fmt::Debug for RunRef<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut list = f.debug_list();
        self.slices(|slice| {
            list.entries(slice);
        });
        list.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run of one slice answers its length, lends its slice, is copied as far as the buffer it
    /// is copied into holds, and is equal to its bytes and prints as them. Turned red by a copy
    /// that writes past a short buffer, or a comparison that reads past a run's end.
    #[test]
    fn a_flat_run_is_its_slice_and_is_copied_as_far_as_it_fits() {
        let flat = RunRef::from(&b"xy"[..]);
        assert_eq!((flat.len(), flat.flat()), (2, Some(&b"xy"[..])));
        let mut short = [9u8; 1];
        assert_eq!(flat.copy_into(&mut short), 1);
        assert_eq!(short, *b"x");
        let mut long = [0u8; 3];
        assert_eq!(flat.copy_into(&mut long), 2);
        assert_eq!(&long, b"xy\0");
        assert_eq!(flat, &b"xy"[..]);
        assert_ne!(flat, RunRef::from(&b"xz"[..]));
        assert_ne!(flat, RunRef::from(&b"x"[..]));
        assert_eq!(std::format!("{flat:?}"), std::format!("{:?}", &b"xy"[..]));
        assert!(RunRef::EMPTY.is_empty());
    }

    /// A run of several slices, as a chain of chunks hands it.
    #[cfg(feature = "advanced-cache")]
    struct Pieces(&'static [&'static [u8]]);

    #[cfg(feature = "advanced-cache")]
    impl RunWalk for Pieces {
        fn len(&self) -> usize {
            self.0.iter().map(|piece| piece.len()).sum()
        }

        fn each(&self, f: &mut dyn FnMut(&[u8])) {
            self.0.iter().for_each(|piece| f(piece));
        }
    }

    /// A walked run answers its length and hands its bytes in order, lends no slice of its own,
    /// and is copied as far as the buffer it is copied into holds. Turned red by a length that
    /// counts one slice, a copy that writes past a short buffer or skips a slice's bytes, or
    /// `flat` lending a walked run's first slice.
    #[cfg(feature = "advanced-cache")]
    #[test]
    fn a_walked_run_is_read_slice_by_slice_and_copied_as_far_as_it_fits() {
        let pieces = Pieces(&[b"ab", b"", b"cde"]);
        let run = RunRef::Walked(&pieces);
        assert_eq!((run.len(), run.is_empty(), run.flat()), (5, false, None));
        let mut seen = [0u8; 6];
        assert_eq!(run.copy_into(&mut seen), 5);
        assert_eq!(&seen, b"abcde\0");
        let mut short = [9u8; 3];
        assert_eq!(run.copy_into(&mut short), 3, "cut inside the last slice");
        assert_eq!(&short, b"abc");
    }

    /// Runs are equal by their bytes across forms and slice breaks, and unequal by a byte or a
    /// length. Turned red by a comparison of the forms or of the first slice alone.
    #[cfg(feature = "advanced-cache")]
    #[test]
    fn runs_are_equal_by_their_bytes_whatever_their_slices() {
        let three = Pieces(&[b"ab", b"c", b"de"]);
        let two = Pieces(&[b"a", b"bcde"]);
        let other = Pieces(&[b"ab", b"x", b"de"]);
        let (three, two, other) = (
            RunRef::Walked(&three),
            RunRef::Walked(&two),
            RunRef::Walked(&other),
        );
        assert_eq!(three, two);
        assert_eq!(three, RunRef::from(&b"abcde"[..]));
        assert_eq!(three, &b"abcde"[..]);
        assert_ne!(three, other);
        assert_ne!(three, RunRef::from(&b"abcd"[..]));
        assert_eq!(
            std::format!("{three:?}"),
            std::format!("{:?}", &b"abcde"[..])
        );
    }

    /// A walked run is copied into a vector of its own in order.
    #[cfg(all(feature = "alloc", feature = "advanced-cache"))]
    #[test]
    fn a_walked_run_is_copied_into_a_vector_in_order() {
        let pieces = Pieces(&[b"ab", b"cd"]);
        assert_eq!(RunRef::Walked(&pieces).to_vec(), b"abcd".to_vec());
    }

    /// A run read whole is borrowed where it lies in one slice and copied together, in order, when
    /// it is walked. Turned red by a flat run copied, or a walked one read as its first slice.
    #[cfg(all(feature = "alloc", feature = "advanced-cache"))]
    #[test]
    fn a_run_read_whole_borrows_one_slice_and_copies_a_walk() {
        let flat = RunRef::Flat(b"abcd");
        assert!(matches!(flat.as_cow(), alloc::borrow::Cow::Borrowed(b) if b == b"abcd"));
        let pieces = Pieces(&[b"ab", b"cd"]);
        assert!(
            matches!(RunRef::Walked(&pieces).as_cow(), alloc::borrow::Cow::Owned(b) if b == b"abcd")
        );
    }
}
