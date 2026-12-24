// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A byte string read where it lies: what a reply's payload, its attachment and its encoding's
//! schema are as a responder hands them on ([`crate::query_sink::AnswerParts`]) and as a get of
//! this session is handed them ([`crate::reply_sink::ReplyRef`]).
//!
//! A run is one form: the bytes in the slice it starts in and the rest of them past it, as a
//! walker of them hands them (a payload of several pieces a program puts), as a buffer of zenoh is
//! a list of slices and one of zenoh-pico an array of them. A byte string in one slice is the run
//! whose rest is empty, so every reader reads both through one body. A run holds a word for its
//! rest only where something lends it one: a put's run ([`RunRef`]), whose payload may be of
//! several pieces. A reply's ([`ReplyRun`]), which a responder and a cache both keep in one
//! slice, is its slice, and no reader of it holds a body for a rest none is lent.

/// What hands the bytes of a run past its first slice ([`Rest::walked`]), and the callback it
/// hands each of them to.
pub use sce_forge_runtime::table::{OnBytes as WalkBytes, RunWalk};

/// The words a put's run holds its rest in: one, as it can lie past its first slice in every
/// build, across the pieces of a payload a program writes or appends, which only the memory bounds.
pub const PUT_REST: usize = 1;

/// The words a reply's run holds its rest in: none, as every reply lies in one slice.
pub const REPLY_REST: usize = 0;

/// A byte string lent for `'a`: its bytes in the slice it starts in and, where it lies past it,
/// the rest of them as a walker hands them ([`Self::along`]). `R` is the words its rest is held
/// in, one or none, by the run's role: a put's ([`RunRef`]) or a reply's ([`ReplyRun`]).
#[derive(Clone, Copy)]
pub struct Run<'a, const R: usize> {
    first: &'a [u8],
    // One code shape in every build: the array's length is what decides whether a rest is held.
    rest: [Option<&'a Rest<'a>>; R],
}

/// The run of a put's byte string: a rest where a payload may be of several pieces.
pub type RunRef<'a> = Run<'a, PUT_REST>;

/// The run of a reply's byte string: its slice.
pub type ReplyRun<'a> = Run<'a, REPLY_REST>;

/// The bytes of a run past its first slice, as a walker of them hands them ([`Self::walked`]).
#[derive(Clone, Copy)]
pub struct Rest<'t> {
    walk: &'t dyn RunWalk,
    len: usize,
}

impl<'t> Rest<'t> {
    /// The slices `walk` hands, as the bytes of a run past its first slice: its length read
    /// once, here, as a codec's run reads it (`FrameRun::walked`).
    pub fn walked(walk: &'t dyn RunWalk) -> Self {
        Self {
            walk,
            len: walk.len(),
        }
    }
}

impl<'a, const R: usize> Run<'a, R> {
    /// The run of no byte.
    pub const EMPTY: Self = Self::of(&[]);

    /// Whether a run of this build can lie past its first slice ([`Self::along`]).
    pub const LENDS_REST: bool = R != 0;

    /// The run of the one slice `bytes`.
    #[inline]
    pub const fn of(bytes: &'a [u8]) -> Self {
        Self::with_rest(bytes, None)
    }

    /// The run of `first` and then the bytes of `rest`; `None` where they are more than this
    /// build's run holds, a rest that holds a byte in a build whose run is its slice
    /// ([`Self::LENDS_REST`]), which a payload of no more pieces than the build's never is.
    #[inline]
    pub fn along(first: &'a [u8], rest: &'a Rest<'a>) -> Option<Self> {
        let rest = (rest.len != 0).then_some(rest);
        if rest.is_some() && !Self::LENDS_REST {
            return None;
        }
        Some(Self::with_rest(first, rest))
    }

    /// The run of `first` and `rest`, which a build that holds no rest has none of.
    #[inline]
    const fn with_rest(first: &'a [u8], rest: Option<&'a Rest<'a>>) -> Self {
        let mut slots = [None; R];
        if let Some(slot) = slots.first_mut() {
            *slot = rest;
        }
        Self { first, rest: slots }
    }

    /// The bytes of the run past its first slice, if it lies past it.
    #[inline]
    const fn rest(&self) -> Option<&'a Rest<'a>> {
        match self.rest.first() {
            Some(rest) => *rest,
            None => None,
        }
    }

    /// The bytes of the run.
    #[inline]
    pub fn len(&self) -> usize {
        // A rest is what its run holds past its first slice: the sum is the run's length.
        self.first
            .len()
            .wrapping_add(self.rest().map_or(0, |rest| rest.len))
    }

    /// Whether the run holds no byte.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hand each slice of the run to `f`, in order.
    #[inline]
    pub fn each(&self, mut f: crate::thin_call::OnBytes<'_>) {
        self.slices(|slice| f.call(slice));
    }

    /// Hand each slice of the run to `f`, in order: its first slice by a call of `f` itself,
    /// so a reader of a run in one slice reads it with no call through a callback.
    #[inline]
    fn slices(&self, mut f: impl FnMut(&[u8])) {
        f(self.first);
        if let Some(rest) = self.rest() {
            rest.walk.each(WalkBytes::new(&mut f));
        }
    }

    /// The bytes, when they lie in one slice the run lends for `'a`; `None` for a run past its
    /// first slice, which a reader takes slice by slice ([`Self::each`]).
    #[inline]
    pub const fn flat(&self) -> Option<&'a [u8]> {
        if self.rest().is_some() {
            return None;
        }
        Some(self.first)
    }

    /// The run's first bytes copied into the start of `out`, as many as `out` holds, and how
    /// many: the run's length when `out` holds it whole. The one copy every reader that keeps a
    /// run where it has room for it makes, wherever the run lies.
    #[inline]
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

    /// The bytes in one slice: borrowed where the run lends one, copied together where it lies in
    /// several, for a reader that takes a byte string only whole.
    #[cfg(feature = "alloc")]
    pub fn as_cow(&self) -> alloc::borrow::Cow<'a, [u8]> {
        match self.flat() {
            Some(bytes) => alloc::borrow::Cow::Borrowed(bytes),
            None => alloc::borrow::Cow::Owned(self.to_vec()),
        }
    }

    /// Whether the bytes from `at` are `bytes`, wherever the run's slices break.
    #[inline]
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

impl<'a> ReplyRun<'a> {
    /// The same bytes as a put's run, which holds a rest wherever a reply's can.
    #[inline]
    pub fn as_put(self) -> RunRef<'a> {
        // A put's run holds as many words for its rest as a reply's, or more (`PUT_REST`).
        RunRef::with_rest(self.first, self.rest())
    }
}

/// A run is what the codec writes slice by slice where it lies (`FrameRun::walked`): its slices
/// in order, the first and then its rest's.
impl<const R: usize> sce_forge_runtime::table::RunWalk for Run<'_, R> {
    fn len(&self) -> usize {
        Run::len(self)
    }

    fn each(&self, mut f: WalkBytes<'_>) {
        f.call(self.first);
        if let Some(rest) = self.rest() {
            rest.walk.each(f);
        }
    }
}

impl<'a, const R: usize> From<&'a [u8]> for Run<'a, R> {
    #[inline]
    fn from(bytes: &'a [u8]) -> Self {
        Self::of(bytes)
    }
}

impl<'a, const N: usize, const R: usize> From<&'a [u8; N]> for Run<'a, R> {
    #[inline]
    fn from(bytes: &'a [u8; N]) -> Self {
        Self::of(bytes)
    }
}

/// Two runs are equal where their bytes are, wherever each breaks.
impl<'b, const R: usize> PartialEq<Run<'b, R>> for Run<'_, R> {
    #[inline]
    fn eq(&self, other: &Run<'b, R>) -> bool {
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

impl<const R: usize> Eq for Run<'_, R> {}

impl<const R: usize> PartialEq<[u8]> for Run<'_, R> {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.len() == other.len() && self.holds_at(0, other)
    }
}

impl<const R: usize> PartialEq<&[u8]> for Run<'_, R> {
    #[inline]
    fn eq(&self, other: &&[u8]) -> bool {
        *self == **other
    }
}

impl<const N: usize, const R: usize> PartialEq<[u8; N]> for Run<'_, R> {
    #[inline]
    fn eq(&self, other: &[u8; N]) -> bool {
        *self == other[..]
    }
}

impl<const N: usize, const R: usize> PartialEq<&[u8; N]> for Run<'_, R> {
    #[inline]
    fn eq(&self, other: &&[u8; N]) -> bool {
        *self == other[..]
    }
}

/// The bytes, as a slice of them prints, wherever the run breaks.
impl<const R: usize> core::fmt::Debug for Run<'_, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut list = f.debug_list();
        self.slices(|slice| {
            list.entries(slice);
        });
        list.finish()
    }
}

/// The slices of a payload of several pieces, as a program's table of them hands them: the walker
/// the tests of every reader of a run lay a run of pieces with ([`Rest::walked`]).
#[cfg(test)]
pub(crate) struct Pieces<'p>(pub(crate) &'p [&'p [u8]]);

#[cfg(test)]
impl RunWalk for Pieces<'_> {
    fn len(&self) -> usize {
        self.0.iter().map(|piece| piece.len()).sum()
    }

    fn each(&self, mut f: WalkBytes<'_>) {
        self.0.iter().for_each(|piece| f.call(piece));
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

    /// The slices of `run`, in order.
    fn slices_of(run: RunRef<'_>) -> std::vec::Vec<std::vec::Vec<u8>> {
        let mut slices = std::vec::Vec::new();
        run.each(crate::thin_call::OnBytes::new(&mut |slice| {
            slices.push(slice.to_vec())
        }));
        slices
    }

    /// A run of a first slice and a walker's rest answers the length of both, hands the first
    /// slice and then the walker's in order, lends no slice of its own, and is copied and compared
    /// across the break; a build whose run is its slice refuses the rest rather than drop it.
    /// Turned red by a length that counts the first slice alone, a walk that skips a piece, or
    /// `along` handing a run without its rest.
    #[test]
    fn a_walked_run_hands_its_first_slice_then_what_its_walker_hands() {
        let pieces = Pieces(&[&b"cd"[..], &b"e"[..]]);
        let rest = Rest::walked(&pieces);
        let run = RunRef::along(b"ab", &rest);
        assert_eq!(
            run.is_some(),
            RunRef::LENDS_REST,
            "refused only where no rest is lent"
        );
        let Some(run) = run else {
            return;
        };
        assert_eq!((run.len(), run.flat()), (5, None));
        assert_eq!(slices_of(run), [&b"ab"[..], b"cd", b"e"]);
        let mut short = [9u8; 3];
        assert_eq!(
            run.copy_into(&mut short),
            3,
            "cut inside the walker's first piece"
        );
        assert_eq!(&short, b"abc");
        assert_eq!(run, &b"abcde"[..]);
        assert_eq!(run, RunRef::of(b"abcde"));
        assert_ne!(run, RunRef::of(b"abcdx"));
    }

    /// A run lent as a walker hands what its own reader hands: its first slice and then its
    /// rest's, in order, through the one callback it is given, so a run walked by another run is
    /// read whole. Turned red by a walk that skips the first slice, hands the rest before it, or
    /// does not hand the callback on to the rest.
    #[test]
    fn a_run_walked_as_a_rest_hands_its_first_slice_then_its_rest() {
        let pieces = Pieces(&[&b"cd"[..], &b"e"[..]]);
        let rest = Rest::walked(&pieces);
        let inner = RunRef::along(b"ab", &rest);
        assert_eq!(
            inner.is_some(),
            RunRef::LENDS_REST,
            "refused only where no rest is lent"
        );
        let Some(inner) = inner else {
            return;
        };
        let mut handed = std::vec::Vec::new();
        RunWalk::each(
            &inner,
            WalkBytes::new(&mut |slice: &[u8]| handed.push(slice.to_vec())),
        );
        assert_eq!(handed, [b"ab".to_vec(), b"cd".to_vec(), b"e".to_vec()]);
        assert_eq!(RunWalk::len(&inner), 5);
        let outer_rest = Rest::walked(&inner);
        let outer = RunRef::along(b"_", &outer_rest).expect("a put's run holds a rest");
        assert_eq!(outer, &b"_abcde"[..]);
    }

    /// A walker that hands no byte leaves the run its first slice, lent flat, in every build.
    /// Turned red by `along` keeping an empty rest, which makes `flat` refuse a run of one slice.
    #[test]
    fn an_empty_rest_leaves_a_run_its_first_slice() {
        let pieces = Pieces(&[]);
        let rest = Rest::walked(&pieces);
        let run = RunRef::along(b"ab", &rest).expect("an empty rest is no rest");
        assert_eq!((run.len(), run.flat()), (2, Some(&b"ab"[..])));
    }

    /// A put's run is the words of its first slice and one more for its rest in every build, as a
    /// payload of pieces may be put in any. Turned red by a put's run that holds no rest, or a
    /// rest of more than one word.
    #[test]
    fn a_put_run_holds_its_rest_in_one_word() {
        let slice = core::mem::size_of::<&[u8]>();
        let word = core::mem::size_of::<usize>();
        assert_eq!(core::mem::size_of::<RunRef<'_>>(), slice + word);
        let pieces = Pieces(&[&b"b"[..]]);
        let rest = Rest::walked(&pieces);
        assert!(RunRef::along(b"a", &rest).is_some(), "a rest lent");
    }

    /// A reply's run is its slice: no build lends it a rest, and one of bytes is refused rather than
    /// dropped. Turned red by a reply that holds the word a put's holds for its pieces.
    #[test]
    fn a_reply_is_its_slice() {
        const { assert!(!ReplyRun::LENDS_REST) };
        assert_eq!(
            core::mem::size_of::<ReplyRun<'_>>(),
            core::mem::size_of::<&[u8]>()
        );
        let pieces = Pieces(&[&b"b"[..]]);
        assert_eq!(ReplyRun::along(b"a", &Rest::walked(&pieces)), None);
        let reply = ReplyRun::of(b"abc");
        assert_eq!(reply.as_put(), RunRef::of(b"abc"));
    }

    /// Runs are equal by their bytes whatever their slice breaks, and unequal by a byte or a
    /// length. Turned red by a comparison of the first slice alone.
    #[test]
    fn runs_are_equal_by_their_bytes_whatever_their_slices() {
        let [three, two, other] = [
            Pieces(&[&b"b"[..], &b"cd"[..], &b"e"[..]]),
            Pieces(&[&b"bcd"[..], &b"e"[..]]),
            Pieces(&[&b"b"[..], &b"xd"[..], &b"e"[..]]),
        ];
        let [three, two, other] = [&three, &two, &other].map(|pieces| Rest::walked(pieces));
        let [three, two, other] =
            [&three, &two, &other].map(|rest| RunRef::along(b"a", rest).expect("a put's"));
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

    /// A run read whole is borrowed where it lies in one slice and copied together, in order, where
    /// it lies in several. Turned red by a flat run copied, or one in pieces read as its first
    /// slice.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_run_read_whole_borrows_one_slice_and_copies_several() {
        let flat = RunRef::of(b"abcd");
        assert!(matches!(flat.as_cow(), alloc::borrow::Cow::Borrowed(b) if b == b"abcd"));
        let pieces = Pieces(&[&b"cd"[..]]);
        let rest = Rest::walked(&pieces);
        let run = RunRef::along(b"ab", &rest).expect("a put's");
        assert_eq!(run.to_vec(), b"abcd".to_vec());
        assert!(matches!(run.as_cow(), alloc::borrow::Cow::Owned(b) if b == b"abcd"));
    }
}
